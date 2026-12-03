import { create } from "zustand";
import { subscribeWithSelector } from "zustand/middleware";
import { todayIsoDate } from "../summaryDate";
import type { ViewMode } from "../summaryTypes";

interface SummaryStore {
  viewMode: ViewMode;
  selectedDate: string; // ISO date yyyy-mm-dd
  expandedClusterIds: Set<string>;

  setViewMode: (mode: ViewMode) => void;
  setSelectedDate: (date: string) => void;
  toggleClusterExpanded: (id: string) => void;
  expandCluster: (id: string) => void;
  collapseCluster: (id: string) => void;
}

export const useSummaryStore = create<SummaryStore>()(
  subscribeWithSelector((set) => ({
    viewMode: "day",
    selectedDate: todayIsoDate(),
    expandedClusterIds: new Set<string>(),

    setViewMode: (mode) => set({ viewMode: mode }),
    setSelectedDate: (date) =>
      set({ selectedDate: date, expandedClusterIds: new Set() }),
    toggleClusterExpanded: (id) =>
      set((state) => {
        const next = new Set(state.expandedClusterIds);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return { expandedClusterIds: next };
      }),
    expandCluster: (id) =>
      set((state) => {
        const next = new Set(state.expandedClusterIds);
        next.add(id);
        return { expandedClusterIds: next };
      }),
    collapseCluster: (id) =>
      set((state) => {
        const next = new Set(state.expandedClusterIds);
        next.delete(id);
        return { expandedClusterIds: next };
      }),
  })),
);
