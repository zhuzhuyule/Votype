import { create } from "zustand";

export interface HistoryFocusTarget {
  /** History entry id. */
  id: number;
  /** Entry timestamp in unix seconds; used to select the right day. */
  timestamp: number;
}

interface HistoryFocusStore {
  pending: HistoryFocusTarget | null;
  /** Ask the app to open the dashboard and scroll to the given entry. */
  request: (target: HistoryFocusTarget) => void;
  /** Consume the pending target (called by the dashboard once handled). */
  consume: () => HistoryFocusTarget | null;
}

/**
 * Cross-section navigation request: lets other pages (e.g. Summary) ask the
 * dashboard to jump to a specific history entry. App switches the section;
 * the dashboard consumes the target and scrolls to it.
 */
export const useHistoryFocusStore = create<HistoryFocusStore>()((set, get) => ({
  pending: null,
  request: (target) => set({ pending: target }),
  consume: () => {
    const target = get().pending;
    if (target) set({ pending: null });
    return target;
  },
}));
