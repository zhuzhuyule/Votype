import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";
import type {
  Notice,
  NoticeLevel,
  NoticeSource,
  NoticesChanged,
} from "../lib/types";

export interface LocalNotice {
  id: string;
  level: NoticeLevel;
  title: string;
  detail?: string;
  action?: { label: string; onClick: () => void };
  kept: boolean;
}

export interface NotifyOptions {
  title: string;
  detail?: string;
  level?: NoticeLevel;
  action?: LocalNotice["action"];
  key?: string;
}

interface NoticeStore {
  notices: Notice[];
  local: LocalNotice[];
  toasts: string[];
  panelOpen: boolean;
  footerShown: boolean;
  initialized: boolean;
  initialize: () => Promise<void>;
  notify: (options: NotifyOptions) => void;
  openPanel: () => void;
  hide: () => void;
  dismiss: (notice: Notice) => void;
  clearLocal: (id: string) => void;
  setFooterShown: (shown: boolean) => void;
}

const prune = (
  state: Pick<NoticeStore, "notices" | "local" | "toasts" | "panelOpen">,
) => ({
  ...state,
  toasts: state.toasts.filter(
    (id) =>
      state.local.some((notice) => notice.id === id) ||
      state.notices.some((notice) => notice.source === id),
  ),
  panelOpen: state.panelOpen && state.notices.length + state.local.length > 0,
});

export const useNoticeStore = create<NoticeStore>()((set, get) => ({
  notices: [],
  local: [],
  toasts: [],
  panelOpen: false,
  footerShown: false,
  initialized: false,

  initialize: async () => {
    if (get().initialized) return;
    set({ initialized: true });

    let changed = false;
    await listen<NoticesChanged>(
      "notices-changed",
      ({ payload: { notices, raised } }) => {
        changed = true;
        set(({ toasts, panelOpen, local }) => {
          const popped: NoticeSource[] =
            raised && !panelOpen ? [raised.source] : [];
          return prune({
            notices,
            local,
            toasts: [...new Set([...toasts, ...popped])],
            panelOpen,
          });
        });
      },
    );

    await listen("open-notices-panel", () => {
      const { notices, local } = get();
      if (notices.length + local.length > 0) {
        set({ panelOpen: true, toasts: [] });
      }
    });

    try {
      const notices = await invoke<Notice[]>("get_active_notices");
      if (!changed) set({ notices });
    } catch (e) {
      console.error("Failed to load active notices:", e);
    }
  },

  notify: ({ title, detail, level = "error", action, key }) =>
    set(({ local, toasts, panelOpen }) => {
      const id = key ?? `${title}|${detail ?? ""}`;
      return {
        local: [
          { id, level, title, detail, action, kept: key !== undefined },
          ...local.filter((notice) => notice.id !== id),
        ],
        toasts: panelOpen ? toasts : [...new Set([...toasts, id])],
      };
    }),

  openPanel: () => set({ panelOpen: true, toasts: [] }),

  hide: () =>
    set(({ local }) => ({
      panelOpen: false,
      toasts: [],
      local: local.filter((notice) => notice.kept),
    })),

  dismiss: (notice) => {
    void invoke("dismiss_notice", {
      source: notice.source,
      code: notice.code,
    });
  },

  clearLocal: (id) =>
    set((state) =>
      prune({
        ...state,
        local: state.local.filter((notice) => notice.id !== id),
      }),
    ),

  setFooterShown: (footerShown) => set({ footerShown }),
}));
