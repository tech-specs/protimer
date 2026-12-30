// The one bridge between UI surfaces and the Rust core. All state mutations
// go through dispatch(); all state arrives via onSnapshot(). The UI never
// owns time or show state.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Command,
  ConfigView,
  Cut,
  Goal,
  MonitorInfo,
  RecoveryView,
  RundownImport,
  SegmentRun,
  StateSnapshot,
} from "./types";

/** Resolves to the reason if the engine refused the command, else null. */
export const dispatch = (cmd: Command, source = "operator_ui") =>
  invoke<string | null>("dispatch", { cmd, source });

export function onSnapshot(cb: (snap: StateSnapshot) => void): Promise<UnlistenFn> {
  let lastSeq = -1;
  return listen<StateSnapshot>("snapshot", (event) => {
    // Drop stale/out-of-order frames.
    if (event.payload.seq > lastSeq) {
      lastSeq = event.payload.seq;
      cb(event.payload);
    }
  });
}

/** Changes to the ways to get back on time, about once a second when late. */
export const onTimeRecovery = (cb: (view: RecoveryView) => void): Promise<UnlistenFn> =>
  listen<RecoveryView>("time-recovery", (event) => cb(event.payload));
export const getTimeRecovery = () => invoke<RecoveryView | null>("get_time_recovery");
/** How the goals would stand after these cuts. Changes nothing. */
export const previewCuts = (cuts: Cut[]) => invoke<Goal[]>("preview_cuts", { cuts });

export function onShowLog(cb: (line: string) => void): Promise<UnlistenFn> {
  return listen<string>("show-log", (event) => cb(event.payload));
}

export function onMonitorsChanged(cb: () => void): Promise<UnlistenFn> {
  return listen("monitors-changed", () => cb());
}

export interface AutosaveHealth {
  status: "healthy" | "delayed" | "failed";
  consecutive_failures: number;
  error: string | null;
}

export function onAutosaveHealth(
  cb: (health: AutosaveHealth) => void,
): Promise<UnlistenFn> {
  return listen<AutosaveHealth>("autosave-health", (e) => cb(e.payload));
}

export interface OutputHealth {
  window_id: string;
  window_open: boolean;
  ready: boolean;
  last_seq: number;
  last_seen_age_ms: number | null;
  monitor_connected: boolean;
  layout_id: string;
  status: "live" | "stale" | "opening" | "closed" | "monitor_disconnected";
}

export function onDisplayHealth(
  cb: (health: OutputHealth[]) => void,
): Promise<UnlistenFn> {
  return listen<OutputHealth[]>("display-health", (e) => cb(e.payload));
}

export interface PreflightCheck {
  id: string;
  label: string;
  status: "pass" | "warn" | "fail";
  detail: string | null;
}

export interface PreflightReport {
  checks: PreflightCheck[];
  can_arm: boolean;
}

export const runShowPreflight = () =>
  invoke<PreflightReport>("run_show_preflight");

export const getSnapshot = () => invoke<StateSnapshot>("get_snapshot");
export const getRunLedger = () => invoke<SegmentRun[]>("get_run_ledger");
export const getConfig = () => invoke<ConfigView>("get_config");
export const listMonitors = () => invoke<MonitorInfo[]>("list_monitors");
export const openOutput = (windowId: string, monitorIndex: number | null) =>
  invoke<void>("open_output", { windowId, monitorIndex });
export const closeOutput = (windowId: string) =>
  invoke<void>("close_output", { windowId });
export const identifyOutputs = () => invoke<void>("identify_outputs");
export const displayReady = (windowId: string) =>
  invoke<void>("display_ready", { windowId });
export const displayHeartbeat = (windowId: string, seq: number) =>
  invoke<void>("display_heartbeat", { windowId, seq });
export const displayEscape = (windowId: string) =>
  invoke<void>("display_escape", { windowId });

export const saveProject = (path: string) => invoke<void>("save_project", { path });
export const loadProject = (path: string) => invoke<void>("load_project_file", { path });
export const readCsvFile = (path: string) =>
  invoke<RundownImport>("read_csv_file", { path });
export const readPastedRundown = (text: string) =>
  invoke<RundownImport>("read_pasted_rundown", { text });
export const exportCsv = (path: string) => invoke<void>("export_csv_file", { path });
export const uploadLogo = (path: string) => invoke<string>("upload_logo", { path });
export const checkRecovery = () =>
  invoke<{ wall_ms: number; downtime_ms: number; has_runtime: boolean } | null>(
    "check_recovery",
  );
export const acceptRecovery = (includeDowntime: boolean) =>
  invoke<void>("accept_recovery", { includeDowntime });
export const declineRecovery = () => invoke<void>("decline_recovery");

/** Resolve an asset id to a URL the webview can load (custom scheme). */
export function assetUrl(assetId: string): string {
  // Windows resolves custom schemes as http(s)://<scheme>.localhost/
  const isWindows = navigator.userAgent.includes("Windows");
  return isWindows
    ? `http://showasset.localhost/${encodeURIComponent(assetId)}`
    : `showasset://localhost/${encodeURIComponent(assetId)}`;
}
