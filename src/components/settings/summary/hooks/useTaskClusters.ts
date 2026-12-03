import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import type { TaskCluster } from "../summaryTypes";

interface TaskClustersState {
  clusters: TaskCluster[];
  loading: boolean;
  generating: boolean;
  error: string | null;
  /** Date whose stored clusters have finished loading (null = not yet). */
  loadedDate: string | null;
}

const cacheByDate = new Map<string, TaskCluster[]>();

export function useTaskClusters(date: string) {
  const { t } = useTranslation();
  const [state, setState] = useState<TaskClustersState>({
    clusters: cacheByDate.get(date) ?? [],
    loading: false,
    generating: false,
    error: null,
    loadedDate: null,
  });
  const mountedRef = useRef(true);
  // Latest requested date; responses for any other date are stale and dropped.
  const dateRef = useRef(date);
  dateRef.current = date;
  const isCurrent = (d: string) => mountedRef.current && dateRef.current === d;

  // Reset visible state as soon as the date changes so the previous day's
  // clusters are never shown (or mistaken as loaded) for the new day.
  useEffect(() => {
    setState({
      clusters: cacheByDate.get(date) ?? [],
      loading: true,
      generating: false,
      error: null,
      loadedDate: null,
    });
  }, [date]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    setState((s) => ({ ...s, loading: true, error: null }));
    try {
      const list = await invoke<TaskCluster[]>("get_task_clusters_by_date", {
        date,
      });
      cacheByDate.set(date, list);
      if (isCurrent(date)) {
        setState((s) => ({
          ...s,
          clusters: list,
          loading: false,
          error: null,
          loadedDate: date,
        }));
      }
    } catch (e) {
      const msg = String(e);
      if (isCurrent(date)) {
        setState((s) => ({
          ...s,
          loading: false,
          error: msg,
          loadedDate: date,
        }));
      }
      toast.error(t("settings.summary.clusterLoadFailed", { error: msg }));
    }
  }, [date]);

  const generate = useCallback(
    async (force: boolean) => {
      setState((s) => ({ ...s, generating: true, error: null }));
      try {
        const list = await invoke<TaskCluster[]>("generate_task_clusters", {
          date,
          force,
        });
        cacheByDate.set(date, list);
        if (isCurrent(date)) {
          setState({
            clusters: list,
            loading: false,
            generating: false,
            error: null,
            loadedDate: date,
          });
        }
        if (force) toast.success(t("settings.summary.clusterRegenerated"));
      } catch (e) {
        const msg = String(e);
        if (isCurrent(date)) {
          setState((s) => ({ ...s, generating: false, error: msg }));
        }
        toast.error(t("settings.summary.aiCallFailed", { error: msg }));
      }
    },
    [date],
  );

  const updateField = useCallback(
    async (
      clusterId: string,
      field: "title" | "status" | "next_step",
      value: string,
    ) => {
      try {
        await invoke("update_task_cluster_field", {
          clusterId,
          field,
          value,
        });
        await refresh();
      } catch (e) {
        toast.error(
          t("settings.summary.clusterUpdateFailed", { error: String(e) }),
        );
      }
    },
    [refresh],
  );

  const split = useCallback(
    async (
      clusterId: string,
      extractIds: number[],
      newTitle: string,
      extractedDurationMs: number,
    ) => {
      try {
        await invoke<string>("split_task_cluster", {
          clusterId,
          extractIds,
          newTitle,
          extractedDurationMs,
        });
        await refresh();
        toast.success(t("settings.summary.splitDone"));
      } catch (e) {
        toast.error(t("settings.summary.splitFailed", { error: String(e) }));
      }
    },
    [refresh],
  );

  const merge = useCallback(
    async (targetClusterId: string, sourceClusterIds: string[]) => {
      try {
        await invoke("merge_task_clusters", {
          targetClusterId,
          sourceClusterIds,
        });
        await refresh();
        toast.success(t("settings.summary.mergeDone"));
      } catch (e) {
        toast.error(t("settings.summary.mergeFailed", { error: String(e) }));
      }
    },
    [refresh],
  );

  const remove = useCallback(
    async (clusterId: string) => {
      try {
        await invoke("delete_task_cluster", { clusterId });
        await refresh();
      } catch (e) {
        toast.error(t("settings.summary.deleteFailed", { error: String(e) }));
      }
    },
    [refresh],
  );

  useEffect(() => {
    refresh();
  }, [refresh]);

  return { ...state, refresh, generate, updateField, split, merge, remove };
}

export type TaskClustersApi = ReturnType<typeof useTaskClusters>;
