import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { desktopApi } from "./api";
import { RewritePopupApp } from "./components/RewritePopupApp";

afterEach(() => {
  cleanup();
});

describe("Votype Desktop Workbench (Votype Shell Layout)", () => {
  it("renders Votype sidebar, persistent footer model switchers, shortcuts page, and pro mode switch", async () => {
    render(<App />);

    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
    });

    // Footer includes unified single model pool switchers (SayIt-Polish + Apple Intelligence + Online peer)
    const llmSelect = screen.getByLabelText("底栏快速切换润色模型") as HTMLSelectElement;
    const optionTexts = Array.from(llmSelect.options).map((o) => o.text);
    expect(optionTexts.some((t) => t.includes("SayIt-Polish 1.7B"))).toBe(true);
    expect(optionTexts.some((t) => t.includes("Apple Intelligence"))).toBe(true);
    expect(optionTexts.some((t) => t.includes("OpenAI Compatible"))).toBe(true);

    // Navigate to Shortcuts view via sidebar and switch shortcut preset
    fireEvent.click(screen.getByRole("button", { name: /快捷键/ }));
    await waitFor(() => {
      expect(screen.getByText("快捷键与触发手势")).toBeTruthy();
      expect(screen.getByText(/键位实时预览/)).toBeTruthy();
    });
    expect(screen.getByText("全局热键已生效")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Option + Z" }));
    await waitFor(() => {
      expect(screen.getAllByText("Option + Z").length).toBeGreaterThan(0);
    });

    // Navigate to Unified Model Pool view
    fireEvent.click(screen.getByRole("button", { name: /^模型/ }));
    await waitFor(() => {
      expect(screen.getByText(/统一模型池（ModelRegistry）/)).toBeTruthy();
      expect(screen.getByText("本地模型存储占用")).toBeTruthy();
    });

    // Toggle Pro Mode via sidebar footer switch to reveal extra sections
    fireEvent.click(screen.getByRole("switch", { name: "切换专业模式" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /词库与学习/ })).toBeTruthy();
      expect(screen.getByRole("button", { name: /接口与系统/ })).toBeTruthy();
    });
  });

  it("opens on-demand review drawer with character diff from dashboard entry card", async () => {
    render(<App />);

    await waitFor(() => {
      expect(screen.getAllByText("复核").length).toBeGreaterThan(0);
    });

    fireEvent.click(screen.getAllByText("复核")[0]);
    await waitFor(() => {
      expect(screen.getByText(/按需复核 · 单篇 Diff 与多模型对比/)).toBeTruthy();
    });
    expect(screen.getAllByText("SayIt-Polish 1.7B（本地 Metal）").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Apple Intelligence（系统原生）").length).toBeGreaterThan(0);

    // Clicking a quick preset rewrite chip syncs updated activeText into the review textarea
    fireEvent.click(screen.getByRole("button", { name: "更简洁" }));
    await waitFor(() => {
      const textarea = screen.getByLabelText("最终润色文本") as HTMLTextAreaElement;
      expect(textarea.value).toContain("按指令「更简洁」已调整");
    });
  });

  it("renders standalone RewritePopupApp with diff stats and revert-to-polished control", async () => {
    const mockState = vi
      .spyOn(desktopApi, "getPopupEditState")
      .mockResolvedValueOnce({
        sessionId: 42,
        historyId: 1,
        originPid: 1001,
        originApp: "Cursor",
        sourceText: "嗯那个帮我看一下接口",
        polishedText: "帮我看一下接口。",
        activeText: "帮我看一下接口。",
        diffChunks: [
          { kind: "delete", text: "嗯那个" },
          { kind: "equal", text: "帮我看一下接口" },
          { kind: "insert", text: "。" },
        ],
        rewriteTurns: [],
        voiceRecording: false,
      });

    render(<RewritePopupApp />);

    await waitFor(() => {
      expect(screen.getByText("Cursor")).toBeTruthy();
      expect((screen.getByLabelText("待插入文本编辑区") as HTMLTextAreaElement).value).toBe(
        "帮我看一下接口。"
      );
    });

    // Editing reveals the 1-click revert button back to polishedText
    fireEvent.change(screen.getByLabelText("待插入文本编辑区"), {
      target: { value: "请帮我检查一下接口定义。" },
    });
    expect(screen.getByRole("button", { name: /还原润色版/ })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /还原润色版/ }));
    expect((screen.getByLabelText("待插入文本编辑区") as HTMLTextAreaElement).value).toBe(
      "帮我看一下接口。"
    );

    // Toggle inline character diff view
    fireEvent.click(screen.getByRole("button", { name: /原文对比/ }));
    expect(screen.getByText("嗯那个")).toBeTruthy();

    // Dedicated non-overlapping status strip sits outside the textarea
    const statusBar = screen.getByTestId("popup-editor-status-bar");
    expect(statusBar.className).not.toContain("absolute");

    // Quick preset chips are cleanly tucked behind the 快捷 toggle by default
    expect(screen.queryByRole("button", { name: "更简洁" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /快捷/ }));
    expect(screen.getByRole("button", { name: "更简洁" })).toBeTruthy();

    // Long text triggers adaptive popup resize wider and taller than baseline 540x320
    const resizeSpy = vi.spyOn(desktopApi, "popupResizeWindow").mockResolvedValue(undefined);
    fireEvent.click(screen.getByRole("button", { name: /返回编辑/ }));
    fireEvent.change(screen.getByLabelText("待插入文本编辑区"), {
      target: {
        value:
          "这是一段非常长的语音听写内容，用于验证弹窗在接收到较多文字时会自动放宽并增高，尽可能一屏展示全部文本且不产生滚动条。".repeat(
            5
          ),
      },
    });
    await waitFor(() => {
      expect(resizeSpy).toHaveBeenCalled();
      const [w, h] = resizeSpy.mock.calls[resizeSpy.mock.calls.length - 1];
      expect(w).toBeGreaterThan(540);
      expect(h).toBeGreaterThan(360);
    });

    resizeSpy.mockRestore();
    mockState.mockRestore();
  });

  it("renders SummaryView, GeneralView controls, AppProfilesEditor, and SystemView remote recorder", async () => {
    render(<App />);

    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
      expect(screen.getByText("近 7 日听写")).toBeTruthy();
    });
    // Default light theme must not set dark class
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    // Switch Dashboard history to Split-Pane Review mode
    fireEvent.click(screen.getByRole("button", { name: /双栏复核/ }));
    await waitFor(() => {
      expect(screen.getByText("增删对照")).toBeTruthy();
    });

    // Summary view
    fireEvent.click(screen.getByRole("button", { name: /工作总结/ }));
    await waitFor(() => {
      expect(screen.getByText("AI 工作总结与任务聚类")).toBeTruthy();
    });

    // General view controls
    fireEvent.click(screen.getByRole("button", { name: /通用设置/ }));
    await waitFor(() => {
      expect(screen.getByText("胶囊弹出位置")).toBeTruthy();
      expect(screen.getByText("刘海灵动岛")).toBeTruthy();
      expect(screen.getByText("测试收音")).toBeTruthy();
      expect(screen.getByText("录音时系统媒体音频策略")).toBeTruthy();
      expect(screen.getByText("闪避降音")).toBeTruthy();
      expect(screen.getByText("快捷语音翻译目标语种")).toBeTruthy();
      expect(screen.getByText("AirPods 蓝牙避让与合盖外接麦切换")).toBeTruthy();
      expect(screen.getByText("文字上屏方式")).toBeTruthy();
      expect(screen.getByText("界面语言与外观主题")).toBeTruthy();
    });

    // Enable Pro Mode -> check AppProfilesEditor, VocabularyView, and SystemView
    fireEvent.click(screen.getByRole("switch", { name: "切换专业模式" }));
    fireEvent.click(screen.getByRole("button", { name: /词库与学习/ }));
    await waitFor(() => {
      expect(screen.getByText("通讯录人名导入")).toBeTruthy();
      expect(screen.getByText("CSV / 文本批量导入")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: /分应用规则/ }));
    await waitFor(() => {
      expect(screen.getByText("新建应用规则")).toBeTruthy();
    });
    fireEvent.click(screen.getByText("新建应用规则"));
    await waitFor(() => {
      expect(screen.getByText("新建分应用规则")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: /接口与系统/ }));
    await waitFor(() => {
      expect(screen.getByText("手机局域网远程语音录入")).toBeTruthy();
      expect(screen.getByRole("button", { name: "检查更新" })).toBeTruthy();
    });
  });

  it("keeps sr-only keycap spans contained inside relative wrappers and opens ⌘K command palette", async () => {
    const { container } = render(<App />);

    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
    });

    // Navigate to ShortcutsView and verify every .sr-only node is contained by a relative parent
    fireEvent.click(screen.getByRole("button", { name: /快捷键/ }));
    await waitFor(() => {
      expect(screen.getByText("快捷键与触发手势")).toBeTruthy();
    });

    const srOnlyNodes = Array.from(container.querySelectorAll(".sr-only"));
    expect(srOnlyNodes.length).toBeGreaterThan(0);
    for (const node of srOnlyNodes) {
      expect(node.parentElement?.className ?? "").toContain("relative");
    }

    // Open ⌘K Command Palette and jump to Models view via Enter
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "快速命令面板" })).toBeTruthy();
    });
    const searchInput = screen.getByPlaceholderText("搜索页面、功能或快捷操作…");
    fireEvent.change(searchInput, { target: { value: "模型" } });
    fireEvent.keyDown(window, { key: "Enter" });

    await waitFor(() => {
      expect(screen.getByText(/统一模型池（ModelRegistry）/)).toBeTruthy();
    });
  });

  it("adapts virtual keyboard and presets across macOS JIS and Windows layouts", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: /快捷键/ }));
    await waitFor(() => {
      expect(screen.getByLabelText("切换虚拟键盘布局")).toBeTruthy();
    });

    const layoutSelect = screen.getByLabelText("切换虚拟键盘布局") as HTMLSelectElement;

    // Switch to Japanese JIS -> reveals かな preset & JIS keys
    fireEvent.change(layoutSelect, { target: { value: "mac_jis" } });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "かな" })).toBeTruthy();
    });

    // Switch to Windows ANSI -> adapts presets to 右 Alt / 右 Ctrl
    fireEvent.change(layoutSelect, { target: { value: "win_ansi" } });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "右 Alt" })).toBeTruthy();
      expect(screen.getByRole("button", { name: "右 Ctrl" })).toBeTruthy();
    });

    // Generic modifier highlights left as primary and right as pale alt; hovering right swaps them
    fireEvent.click(screen.getByRole("button", { name: "Alt + Space" }));
    await waitFor(() => {
      const leftOpt = document.querySelector('[data-key-id="left_option"]');
      const rightOpt = document.querySelector('[data-key-id="right_option"]');
      expect(leftOpt?.getAttribute("data-highlight")).toBe("primary");
      expect(rightOpt?.getAttribute("data-highlight")).toBe("alt");
    });

    const rightOpt = document.querySelector('[data-key-id="right_option"]')!;
    fireEvent.mouseEnter(rightOpt);
    await waitFor(() => {
      const leftOpt = document.querySelector('[data-key-id="left_option"]');
      expect(leftOpt?.getAttribute("data-highlight")).toBe("alt");
      expect(rightOpt.getAttribute("data-highlight")).toBe("primary");
    });
  });

  it("supports next-time app rule jump with Esc return, in-place PencilGuard, and dual accent skin", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
      expect(screen.getByRole("button", { name: /下次这样写/ })).toBeTruthy();
    });

    // 1. Click "下次这样写" -> jumps to AppProfilesEditor with prefilled rule + return breadcrumb
    fireEvent.click(screen.getByRole("button", { name: /下次这样写/ }));
    await waitFor(() => {
      expect(screen.getByText(/返回刚才的听写记录/)).toBeTruthy();
      expect(screen.getByText("分应用规则管理")).toBeTruthy();
    });

    // Return to dashboard via Esc breadcrumb
    fireEvent.click(screen.getByText(/返回刚才的听写记录/));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /下次这样写/ })).toBeTruthy();
    });

    // 2. Open ReviewDrawer, edit text, press Esc -> triggers in-place PencilGuard instead of closing
    fireEvent.click(screen.getAllByText("复核")[0]);
    await waitFor(() => {
      expect(screen.getByLabelText("最终润色文本")).toBeTruthy();
    });
    fireEvent.change(screen.getByLabelText("最终润色文本"), {
      target: { value: "手动修改过的待复核文本" },
    });
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByText(/复核正文有尚未复制或保存的手动修改/)).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("button", { name: "放弃并关闭" }));
    await waitFor(() => {
      expect(screen.queryByLabelText("最终润色文本")).toBeNull();
    });

    // 3. Switch accent skin to 留白青绿 in GeneralView -> sets data-skin="teal"
    fireEvent.click(screen.getByRole("button", { name: /通用设置/ }));
    await waitFor(() => {
      expect(screen.getByLabelText("主色皮肤")).toBeTruthy();
    });
    fireEvent.change(screen.getByLabelText("主色皮肤"), {
      target: { value: "teal" },
    });
    await waitFor(() => {
      expect(document.documentElement.dataset.skin).toBe("teal");
    });
    fireEvent.change(screen.getByLabelText("主色皮肤"), {
      target: { value: "cobalt" },
    });
    await waitFor(() => {
      expect(document.documentElement.dataset.skin).toBeUndefined();
    });
  });

  it("supports 4-step pipeline popover, 3-layer rule simulator proof, gesture tester, and acoustic diagrams", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Votype")).toBeTruthy();
    });

    // 1. Open bottom-bar 4-step pipeline route popover
    fireEvent.click(screen.getByRole("button", { name: "查看数据去向与四步处理路径" }));
    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "四步处理路径与数据去向" })).toBeTruthy();
      expect(screen.getByText("1. 收音采集")).toBeTruthy();
      expect(screen.getByText("4. 安全上屏")).toBeTruthy();
    });

    // 1b. Dashboard timeline groups by day, exposes 1-click quick insert, and tucks secondary entry actions under 更多操作
    expect(screen.getByText("今天")).toBeTruthy();
    const quickInsertSpy = vi.spyOn(desktopApi, "quickInsertText").mockResolvedValueOnce({
      pasted: true,
      targetApp: "Cursor",
      fallbackCopied: false,
    });
    fireEvent.click(screen.getAllByRole("button", { name: "快速插入到上一个应用" })[0]);
    await waitFor(() => {
      expect(quickInsertSpy).toHaveBeenCalledTimes(1);
    });
    quickInsertSpy.mockRestore();

    expect(screen.queryByRole("menuitem", { name: "直接编辑" })).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: "更多操作" })[0]);
    await waitFor(() => {
      expect(screen.getByRole("menuitem", { name: "直接编辑" })).toBeTruthy();
      expect(screen.getByRole("menuitem", { name: "重新润色" })).toBeTruthy();
      expect(screen.getByRole("menuitem", { name: "删除记录" })).toBeTruthy();
    });
    fireEvent.keyDown(document, { key: "Escape" });

    // 2. Open ShortcutsView gesture rhythm tester
    fireEvent.click(screen.getByRole("button", { name: /快捷键/ }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "试手感" })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("button", { name: "试手感" }));
    await waitFor(() => {
      expect(screen.getByText(/按住此处或空格试手感/)).toBeTruthy();
    });

    // 3. Check GeneralView acoustic visual diagrams
    fireEvent.click(screen.getByRole("button", { name: /通用设置/ }));
    await waitFor(() => {
      expect(screen.getByText("开头防吞字预缓冲（250ms）")).toBeTruthy();
      expect(screen.getByText("三阶段背景媒体音量曲线")).toBeTruthy();
    });

    // 4. Enable Pro mode -> open AppProfilesEditor -> verify RuleSimulatorCard & 3-layer proof sheet
    fireEvent.click(screen.getByRole("switch", { name: "切换专业模式" }));
    fireEvent.click(screen.getByRole("button", { name: /分应用规则/ }));
    await waitFor(() => {
      expect(screen.getByText(/规则实时试演台/)).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("button", { name: /为什么这样写/ }));
    await waitFor(() => {
      expect(screen.getByLabelText("三层规则优先级证明单")).toBeTruthy();
      expect(screen.getByText(/第 1 层 · 指定窗口标题子规则/)).toBeTruthy();
      expect(screen.getByText(/第 3 层 · 全局通用默认/)).toBeTruthy();
    });
  });
});
