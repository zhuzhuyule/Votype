#[cfg(not(target_os = "macos"))]
use crate::active_window::fetch_active_window;
#[cfg(target_os = "macos")]
use crate::active_window::safe_fetch_frontmost_app_macos as fetch_active_window;
use crate::active_window::ActiveWindowInfo;
use log::warn;
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

/// 后台轮询保存的"最近一次非 Votype 自身的 frontmost app"。
/// `quick_insert_to_target` 命令以此为目标做 focus + paste。
static LAST_EXTERNAL_FRONTMOST: Lazy<StdMutex<Option<ActiveWindowInfo>>> =
    Lazy::new(|| StdMutex::new(None));

/// 保证 `start()` 只生效一次——重复调用会被忽略，避免双轮询竞争 slot。
static STARTED: AtomicBool = AtomicBool::new(false);

/// 前台切换预热状态机（PID 去重 + 冷却节流）。
static PREWARM_TRACKER: Lazy<StdMutex<PrewarmTracker>> =
    Lazy::new(|| StdMutex::new(PrewarmTracker::new(PREWARM_COOLDOWN)));

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const PREWARM_COOLDOWN: Duration = Duration::from_secs(60);
const PREWARM_MAX_TRACKED_PIDS: usize = 256;

/// 追踪前台外部应用的 PID 切换并执行去重与冷却节流，避免频繁重复调用
/// `AXUIElementSetAttributeValue(..., AXManualAccessibility, true)`。
pub(crate) struct PrewarmTracker {
    last_external_pid: Option<i32>,
    warmed_at: HashMap<i32, Instant>,
    cooldown: Duration,
}

impl PrewarmTracker {
    pub(crate) fn new(cooldown: Duration) -> Self {
        Self {
            last_external_pid: None,
            warmed_at: HashMap::new(),
            cooldown,
        }
    }

    /// 记录一次检测到的前台 PID，并决定是否应当触发异步预热：
    /// - 忽略无效 PID（0 或溢出 i32）与自身 PID（不覆盖 `last_external_pid`）
    /// - PID 未变化时跳过
    /// - 同一 PID 在 `cooldown` 冷却窗口内已预热过时跳过
    /// - 超出容量上限时优先清理过期项，再淘汰最旧项，防止长驻内存增长
    pub(crate) fn record_and_should_prewarm(
        &mut self,
        pid: u64,
        self_pid: u64,
        now: Instant,
    ) -> Option<i32> {
        if pid == 0 || pid == self_pid {
            return None;
        }
        let pid_i32 = i32::try_from(pid).ok()?;
        if pid_i32 <= 0 {
            return None;
        }

        if self.last_external_pid == Some(pid_i32) {
            return None;
        }
        self.last_external_pid = Some(pid_i32);

        if let Some(&prev) = self.warmed_at.get(&pid_i32) {
            if now.saturating_duration_since(prev) < self.cooldown {
                return None;
            }
        }

        if self.warmed_at.len() >= PREWARM_MAX_TRACKED_PIDS
            && !self.warmed_at.contains_key(&pid_i32)
        {
            let cooldown = self.cooldown;
            self.warmed_at
                .retain(|_, ts| now.saturating_duration_since(*ts) < cooldown);
            if self.warmed_at.len() >= PREWARM_MAX_TRACKED_PIDS {
                if let Some((&oldest_pid, _)) = self.warmed_at.iter().min_by_key(|(_, ts)| **ts) {
                    self.warmed_at.remove(&oldest_pid);
                }
            }
        }

        self.warmed_at.insert(pid_i32, now);
        Some(pid_i32)
    }
}

/// 决定一次轮询的 fetch 结果是否应该写入 slot：
/// - Ok(info) 且 pid != self → 返回 Some(info)（覆盖 slot）
/// - Ok(info) 且 pid == self → None（保留旧 slot）
/// - Err → None（保留旧 slot）
///
/// 纯函数，供轮询循环与单测共用。
pub(crate) fn next_slot_value(
    fetched: Result<ActiveWindowInfo, String>,
    self_pid: u64,
) -> Option<ActiveWindowInfo> {
    match fetched {
        Ok(info) if info.process_id != self_pid => Some(info),
        _ => None,
    }
}

pub(crate) fn set_last_external_frontmost(info: ActiveWindowInfo) {
    let mut slot = LAST_EXTERNAL_FRONTMOST
        .lock()
        .expect("LAST_EXTERNAL_FRONTMOST poisoned");
    *slot = Some(info);
}

/// 更新最近外部前台应用，并在 PID 切换且通过节流检查时异步预热目标进程的
/// `AXManualAccessibility`。使用 `tauri::async_runtime::spawn_blocking`，
/// 不阻塞主线程/轮询协程，也不使用裸 `tokio::spawn`。
fn handle_external_frontmost(info: ActiveWindowInfo, self_pid: u64) {
    let pid = info.process_id;
    set_last_external_frontmost(info);

    let target_pid = {
        let mut tracker = PREWARM_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        tracker.record_and_should_prewarm(pid, self_pid, Instant::now())
    };

    if let Some(target_pid) = target_pid {
        tauri::async_runtime::spawn_blocking(move || {
            crate::ax_snapshot::warm_application_accessibility(target_pid);
        });
    }
}

/// 命令侧使用：取一份 slot 的克隆，None 表示还没追踪到外部 app（应用刚启动或 Wayland 抓不到）。
pub fn get_last_external_frontmost() -> Option<ActiveWindowInfo> {
    let slot = LAST_EXTERNAL_FRONTMOST
        .lock()
        .expect("LAST_EXTERNAL_FRONTMOST poisoned");
    slot.clone()
}

/// 在 macOS 上注册 `NSWorkspaceDidActivateApplicationNotification` 监听，
/// 在应用切换瞬间即时更新外部前台应用并触发异步 AX 预热（与 500ms 轮询互补，
/// 通过 `PREWARM_TRACKER` 统一去重与节流）。
#[cfg(target_os = "macos")]
fn install_workspace_activation_observer(self_pid: u64) {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::ffi::CStr;
    use std::os::raw::c_char;
    use std::ptr::{self, NonNull};

    unsafe {
        let workspace_cls = class!(NSWorkspace);
        let workspace: Retained<AnyObject> = msg_send![workspace_cls, sharedWorkspace];
        let center: Option<Retained<AnyObject>> = msg_send![&*workspace, notificationCenter];
        let Some(center) = center else {
            warn!("[ForegroundTracker] NSWorkspace notificationCenter returned nil");
            return;
        };

        let notif_name = NSString::from_str("NSWorkspaceDidActivateApplicationNotification");
        let handler = RcBlock::new(move |notification: NonNull<AnyObject>| {
            let notif = notification.as_ref();
            let user_info: Option<Retained<AnyObject>> = msg_send![notif, userInfo];
            let Some(user_info) = user_info else {
                return;
            };

            let app_key = NSString::from_str("NSWorkspaceApplicationKey");
            let app: Option<Retained<AnyObject>> = msg_send![&*user_info, objectForKey: &*app_key];
            let Some(app) = app else {
                return;
            };

            let pid_i32: i32 = msg_send![&*app, processIdentifier];
            if pid_i32 <= 0 {
                return;
            }
            let pid = pid_i32 as u64;
            if pid == self_pid {
                return;
            }

            let read_ns_string = |obj: Option<Retained<AnyObject>>| -> Option<String> {
                let ns = obj?;
                let utf8: *const c_char = msg_send![&*ns, UTF8String];
                if utf8.is_null() {
                    return None;
                }
                Some(CStr::from_ptr(utf8).to_string_lossy().into_owned())
            };

            let name_obj: Option<Retained<AnyObject>> = msg_send![&*app, localizedName];
            let app_name = read_ns_string(name_obj).unwrap_or_else(|| "Unknown".to_string());
            let bundle_obj: Option<Retained<AnyObject>> = msg_send![&*app, bundleIdentifier];
            let bundle_id = read_ns_string(bundle_obj).unwrap_or_default();

            let info = ActiveWindowInfo {
                title: String::new(),
                app_name,
                window_id: bundle_id,
                process_id: pid,
                process_path: String::new(),
                position: crate::active_window::WindowPosition {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                },
            };
            handle_external_frontmost(info, self_pid);
        });

        let null_obj: *const AnyObject = ptr::null();
        let null_queue: *const AnyObject = ptr::null();
        let block_ptr: &block2::Block<dyn Fn(NonNull<AnyObject>)> = &handler;
        let token: Option<Retained<AnyObject>> = msg_send![
            &*center,
            addObserverForName: &*notif_name,
            object: null_obj,
            queue: null_queue,
            usingBlock: block_ptr
        ];

        if let Some(token) = token {
            // AppKit expects the observer token and block to stay alive for the process lifetime.
            std::mem::forget(token);
            std::mem::forget(handler);
            log::info!(
                "[ForegroundTracker] installed NSWorkspaceDidActivateApplicationNotification observer"
            );
        } else {
            warn!("[ForegroundTracker] failed to register NSWorkspace activation observer");
        }
    }
}

/// 启动后台轮询。在 `lib.rs` 的 setup 中调用一次即可——任务永久存活到进程退出。
/// 取自身 pid 后传入闭包，避免每次循环都 syscall。
///
/// 幂等：重复调用直接返回并打 warn，防止多个 poller 同时写 slot。
pub fn start() {
    if STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        warn!("[ForegroundTracker] start() called more than once; ignoring duplicate invocation");
        return;
    }

    let self_pid = std::process::id() as u64;

    #[cfg(target_os = "macos")]
    install_workspace_activation_observer(self_pid);

    tauri::async_runtime::spawn(async move {
        // 仅在「fetch 状态由 Ok 翻成 Err」的边沿打一行 warn，方便排查权限/Wayland 失败。
        // 其余正常轮询不输出日志——slot 更新由 backend 自己维护，不对外暴露监控信息。
        let mut last_poll_ok = true;
        loop {
            tokio::time::sleep(POLL_INTERVAL).await;
            let fetched = fetch_active_window();
            let this_poll_ok = fetched.is_ok();
            if !this_poll_ok && last_poll_ok {
                if let Err(ref err) = fetched {
                    warn!(
                        "[ForegroundTracker] active window fetch started failing: {}",
                        err
                    );
                }
            }
            last_poll_ok = this_poll_ok;

            if let Some(info) = next_slot_value(fetched, self_pid) {
                handle_external_frontmost(info, self_pid);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::active_window::WindowPosition;

    fn snap(pid: u64, app: &str) -> ActiveWindowInfo {
        ActiveWindowInfo {
            title: format!("{app}-title"),
            app_name: app.to_string(),
            window_id: format!("w-{pid}"),
            process_id: pid,
            process_path: format!("/Applications/{app}.app"),
            position: WindowPosition {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
        }
    }

    // Slot tests touch a shared global; serialize them so cargo's parallel
    // runner doesn't make them flake.
    static SLOT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn next_slot_value_returns_info_for_external_pid() {
        let result = next_slot_value(Ok(snap(99, "VSCode")), 12345);
        assert!(
            matches!(result, Some(ref info) if info.process_id == 99 && info.app_name == "VSCode"),
            "expected Some(info) with VSCode, got {:?}",
            result
        );
    }

    #[test]
    fn next_slot_value_skips_self_pid() {
        let result = next_slot_value(Ok(snap(12345, "Votype")), 12345);
        assert!(result.is_none(), "self pid must not write to slot");
    }

    #[test]
    fn next_slot_value_skips_fetch_error() {
        let result = next_slot_value(Err("permission denied".to_string()), 12345);
        assert!(result.is_none(), "fetch error must leave slot untouched");
    }

    #[test]
    fn set_then_get_round_trip() {
        let _guard = SLOT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_last_external_frontmost(snap(77, "Chrome"));
        let got = get_last_external_frontmost().expect("slot should hold value");
        assert_eq!(got.process_id, 77);
        assert_eq!(got.app_name, "Chrome");
    }

    #[test]
    fn later_set_overwrites_earlier_value() {
        let _guard = SLOT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_last_external_frontmost(snap(77, "Chrome"));
        set_last_external_frontmost(snap(88, "Slack"));
        let got = get_last_external_frontmost().expect("slot should hold value");
        assert_eq!(got.process_id, 88);
        assert_eq!(got.app_name, "Slack");
    }

    #[test]
    fn prewarm_triggers_on_new_external_pid_and_deduplicates_same_pid() {
        let mut tracker = PrewarmTracker::new(Duration::from_secs(60));
        let t0 = Instant::now();
        let self_pid = 9999;

        assert_eq!(
            tracker.record_and_should_prewarm(101, self_pid, t0),
            Some(101)
        );
        assert_eq!(
            tracker.record_and_should_prewarm(101, self_pid, t0 + Duration::from_millis(500)),
            None
        );
        assert_eq!(
            tracker.record_and_should_prewarm(101, self_pid, t0 + Duration::from_secs(120)),
            None
        );
    }

    #[test]
    fn prewarm_rejects_self_zero_and_overflow_pids() {
        let mut tracker = PrewarmTracker::new(Duration::from_secs(60));
        let t0 = Instant::now();
        let self_pid = 12345;

        assert_eq!(tracker.record_and_should_prewarm(0, self_pid, t0), None);
        assert_eq!(
            tracker.record_and_should_prewarm(self_pid, self_pid, t0),
            None
        );
        assert_eq!(
            tracker.record_and_should_prewarm(u64::MAX, self_pid, t0),
            None
        );
        assert_eq!(
            tracker.record_and_should_prewarm((i32::MAX as u64) + 1, self_pid, t0),
            None
        );

        // Switching to valid pid, then self, then back to same valid pid stays deduplicated.
        assert_eq!(
            tracker.record_and_should_prewarm(200, self_pid, t0),
            Some(200)
        );
        assert_eq!(
            tracker.record_and_should_prewarm(self_pid, self_pid, t0 + Duration::from_secs(1)),
            None
        );
        assert_eq!(
            tracker.record_and_should_prewarm(200, self_pid, t0 + Duration::from_secs(2)),
            None
        );
    }

    #[test]
    fn prewarm_throttles_switch_back_within_cooldown_and_rewarms_after_expiry() {
        let mut tracker = PrewarmTracker::new(Duration::from_secs(60));
        let t0 = Instant::now();
        let self_pid = 9999;

        // Chrome (100) -> Cursor (200) -> Chrome (100) within cooldown
        assert_eq!(
            tracker.record_and_should_prewarm(100, self_pid, t0),
            Some(100)
        );
        assert_eq!(
            tracker.record_and_should_prewarm(200, self_pid, t0 + Duration::from_secs(5)),
            Some(200)
        );
        assert_eq!(
            tracker.record_and_should_prewarm(100, self_pid, t0 + Duration::from_secs(10)),
            None
        );

        // Switch away and return to Chrome after cooldown expires -> re-warms
        assert_eq!(
            tracker.record_and_should_prewarm(200, self_pid, t0 + Duration::from_secs(70)),
            Some(200)
        );
        assert_eq!(
            tracker.record_and_should_prewarm(100, self_pid, t0 + Duration::from_secs(71)),
            Some(100)
        );
    }

    #[test]
    fn prewarm_tracker_bounds_map_size() {
        let mut tracker = PrewarmTracker::new(Duration::from_secs(60));
        let t0 = Instant::now();
        let self_pid = 999_999;

        for i in 1..=(PREWARM_MAX_TRACKED_PIDS as u64 + 50) {
            let res = tracker.record_and_should_prewarm(i, self_pid, t0 + Duration::from_millis(i));
            assert_eq!(res, Some(i as i32));
        }
        assert!(tracker.warmed_at.len() <= PREWARM_MAX_TRACKED_PIDS);
    }
}
