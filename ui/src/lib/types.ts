// Hand-written mirrors of the Rust wire types (hardout-core). The contract
// is enforced two-sided: cargo test writes golden JSON fixtures, and
// types.test.ts parses them against these shapes.

export type Phase = "idle" | "green" | "amber" | "red" | "overtime";

export interface TimerView {
  remaining_ms: number; // signed; negative = overtime
  elapsed_ms: number;
  allotted_ms: number;
  adjustment_ms: number;
  running: boolean;
  phase: Phase;
}

export type TrtMode =
  | { mode: "count_up" }
  | { mode: "count_down"; from: number };

export interface TrtView {
  elapsed_ms: number;
  remaining_ms: number | null;
  mode: "count_up" | "count_down";
  from?: number;
  running: boolean;
}

export interface CueInfo {
  id: string;
  title: string;
  presenter: string;
  notes: string;
  planned_ms: number;
  /// Scheduled start, ms since local midnight; null for duration-only rundowns.
  scheduled_start_ms: number | null;
  /// Hard anchor: starts at its scheduled time regardless of prior overruns.
  anchor: boolean;
}

export interface CueView {
  index: number | null;
  total: number;
  current: CueInfo | null;
  next: CueInfo | null;
}

export interface MessageView {
  text: string;
  flash: boolean;
  expires_in_ms: number | null;
}

export interface StateSnapshot {
  seq: number;
  timer: TimerView;
  trt: TrtView;
  diff_ms: number; // positive = behind schedule, negative = ahead
  clock_ms: number;
  cue: CueView;
  message: MessageView | null;
  blackout: boolean;
  flash_seq: number;
  /// Bumps when the live segment's time runs out, bell on or off.
  time_up_seq: number;
  theme_rev: number;
  layout_rev: number;
  /// Bumps when rundown content changes — refetch the segment list then.
  rundown_rev: number;
  /// Bumps on any document mutation (rundown/theme/layouts/outputs/settings).
  doc_rev: number;
  show_mode: ShowMode;
}

export type ShowMode = "setup" | "show";

// ---- Crew page (GET /api/v1/crew) ----

/// All times are ms since midnight on the show day.
export interface CrewItem {
  id: string;
  title: string;
  presenter: string;
  planned_ms: number;
  original_ms: number; // the length in the plan; differs once cut
  dropped: boolean;
  status: "past" | "standby" | "live" | "upcoming";
  anchor: boolean;
  planned_start_ms: number | null;
  expected_start_ms: number | null; // null once started
  expected_end_ms: number | null; // null once past
  cut_needed_ms: number; // anchors: time the items before it must lose
}

export interface CrewView {
  show: string;
  now_ms: number | null;
  show_mode: ShowMode;
  timer: { remaining_ms: number; running: boolean; phase: Phase } | null;
  late_ms: number | null; // negative = early
  planned_end_ms: number | null;
  expected_end_ms: number | null;
  items: CrewItem[];
}

// ---- Getting back on time ----

export interface Cut {
  id: string;
  planned_ms: number; // the new length; ignored when dropped
  dropped: boolean;
}

/// Something the show is about to miss.
export interface Goal {
  anchor: string | null; // null = the end of the show
  title: string;
  at_ms: number | null; // since midnight on the show day
  over_ms: number; // negative = time to spare
}

export interface RecoveryItem {
  id: string;
  title: string;
  planned_ms: number;
  can_drop: boolean;
}

export type OptionKind = "trim_evenly" | "fewest_changes" | "drop_one";

export interface RecoveryRequest {
  by: string; // as typed by the show lead; may be empty
  items: RecoveryItem[];
  cuts: Cut[];
  status: "waiting" | "accepted" | "declined" | "lapsed";
}

export interface RecoveryOption {
  kind: OptionKind;
  cuts: Cut[]; // all trims or all drops
  goals: Goal[]; // as they would then stand
}

export interface RecoveryView {
  /// Cuts are only accepted with the stamp they were worked out for.
  stamp: string;
  goals: Goal[]; // empty when on time
  items: RecoveryItem[];
  options: RecoveryOption[];
  request: RecoveryRequest | null;
  lead_applies: boolean; // a show lead's choice needs no OK
  can_undo: boolean;
  can_restore: boolean;
}

export type SchedulePolicy = "flexible_rundown" | "fixed_schedule";

// ---- Rundown / project ----

export interface Thresholds {
  amber_remaining: number;
  red_remaining: number;
}

export interface Segment {
  id: string;
  title: string;
  presenter: string;
  planned: number; // ms
  original_planned: number | null; // set once cut to get back on time
  dropped: boolean; // passed over by Next and Prev
  protected: boolean; // never cut to get back on time
  notes: string;
  thresholds: Thresholds | null;
  /// Wall-clock start as minutes since local midnight; null = follows the
  /// previous segment (duration-only rundown).
  scheduled_start: number | null;
  anchor: boolean;
}

export interface Rundown {
  segments: Segment[];
}

export type RunOutcome = "live" | "completed" | "abandoned" | "skipped";

/// One occurrence of a segment holding the stage (append-only history).
export interface SegmentRun {
  run_id: string;
  segment_id: string;
  title: string;
  planned: number; // ms
  actual: number; // ms; 0 while live
  outcome: RunOutcome;
  started_wall_ms: number;
  ended_wall_ms: number | null;
}

export interface MessagePreset {
  text: string;
  flash: boolean;
  auto_clear_ms: number | null;
}

export interface Settings {
  default_thresholds: Thresholds;
  auto_start_on_advance: boolean;
  trt_mode: TrtMode;
  message_presets: MessagePreset[];
  schedule_policy: SchedulePolicy;
  time_up_bell: boolean;
  lead_applies: boolean;
}

export interface MonitorRef {
  name: string | null;
  position: [number, number];
  size: [number, number];
}

export interface OutputConfig {
  window_id: string;
  monitor: MonitorRef | null;
  layout_id: string;
}

// ---- Layout / theme ----

export interface RectShape {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type ComponentKind =
  | "speaker_timer"
  | "trt"
  | "diff"
  | "clock"
  | "message"
  | "logo"
  | "presenter"
  | "next_up"
  | "progress_bar"
  | "label";

export interface Style {
  color?: string;
  background?: string;
  fontFamily?: string;
  fontWeight?: number;
  fontSize?: number;
  align?: string;
  [k: string]: unknown;
}

export interface ComponentInstance {
  id: string;
  kind: ComponentKind;
  rect: RectShape;
  style: Style;
  props: Record<string, unknown>;
}

export interface Layout {
  schema: number;
  id: string;
  name: string;
  canvas: { w: number; h: number };
  components: ComponentInstance[];
}

export interface Theme {
  colors: Record<string, string>;
  fonts: Record<string, string>;
}

export interface ProjectMeta {
  name: string;
  client: string;
  venue: string;
}

export interface Project {
  schema: number;
  meta: ProjectMeta;
  settings: Settings;
  rundown: Rundown;
  theme: Theme;
  /** Published layouts only — what live displays render. */
  layouts: Layout[];
  /** Unpublished editor drafts; ignored by live outputs. */
  layout_drafts?: Layout[];
  outputs: OutputConfig[];
}

// ---- Commands (tagged like the serde enum) ----

export type Command =
  | { type: "start_timer" }
  | { type: "pause_timer" }
  | { type: "toggle_timer" }
  | { type: "reset_timer"; confirm?: boolean }
  | { type: "adjust_timer"; delta_ms: number }
  | { type: "next_cue" }
  | { type: "prev_cue" }
  | { type: "jump_to_cue"; id: string }
  | { type: "jump_to_index"; index: number }
  | { type: "start_trt" }
  | { type: "pause_trt" }
  | { type: "reset_trt"; confirm?: boolean }
  | { type: "set_trt_mode"; mode: TrtMode }
  | { type: "pause_all" }
  | { type: "set_message"; text: string; flash?: boolean; auto_clear_ms?: number | null }
  | { type: "message_preset"; n: number }
  | { type: "clear_message" }
  | { type: "blackout"; on: boolean }
  | { type: "flash_displays" }
  | { type: "upsert_segment"; segment: Segment; at?: number | null }
  | { type: "remove_segment"; id: string }
  | { type: "move_segment"; id: string; to: number }
  | { type: "set_rundown"; rundown: Rundown }
  | { type: "append_segments"; segments: Segment[] }
  | { type: "set_theme"; theme: Theme }
  | { type: "set_default_thresholds"; thresholds: Thresholds }
  | { type: "set_auto_start"; on: boolean }
  | { type: "set_schedule_policy"; policy: SchedulePolicy }
  | { type: "set_time_up_bell"; on: boolean }
  | { type: "apply_recovery"; stamp: string; cuts: Cut[] }
  | { type: "request_recovery"; stamp: string; cuts: Cut[]; by: string } // from the show lead's page
  | { type: "decline_recovery" }
  | { type: "undo_recovery" }
  | { type: "restore_originals" }
  | { type: "set_lead_applies"; on: boolean }
  | { type: "set_show_mode"; mode: ShowMode }
  | { type: "upsert_layout"; layout: Layout }
  | { type: "publish_layout"; id: string }
  | { type: "discard_layout_draft"; id: string }
  | { type: "remove_layout"; id: string }
  | { type: "assign_layout"; window: string; layout_id: string }
  | { type: "set_outputs"; outputs: OutputConfig[] }
  | { type: "load_project"; project: Project };

// ---- App-layer views (Tauri commands, not part of the engine wire) ----

export interface MonitorInfo {
  index: number;
  name: string | null;
  position: [number, number];
  size: [number, number];
  scale: number;
  is_primary: boolean;
  in_use_by: string | null;
}

/// Spreadsheet rows read for the import preview; nothing is applied yet.
export interface RundownImport {
  rows: { segment: Segment; problems: string[] }[];
  skipped: string[];
}

export interface ConfigView {
  meta: ProjectMeta;
  theme: Theme;
  /** Published layouts (+ builtins). Live displays render from this list. */
  layouts: Layout[];
  /** Unpublished editor drafts. Never assigned to live outputs. */
  layout_drafts: Layout[];
  outputs: OutputConfig[];
  settings: Settings;
  asset_ids: string[];
}
