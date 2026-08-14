use crate::layout::{Layout, Theme};
use crate::project::{Project, SchedulePolicy};
use crate::rundown::{Rundown, Segment, SegmentId, Thresholds};
use crate::snapshot::ShowMode;
use crate::timer::TrtMode;
use serde::{Deserialize, Serialize};

/// THE control surface. Operator UI, keyboard, HTTP, WebSocket, and OSC all
/// serialize into this enum and converge on one mpsc into the engine actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    // Speaker timer transport
    StartTimer,
    PauseTimer,
    ToggleTimer,
    /// Reset the speaker timer. In Show Mode, requires `confirm: true`
    /// (deliberate intent — bare `R` / remote reset is rejected while armed).
    ResetTimer {
        #[serde(default)]
        confirm: bool,
    },
    /// Positive grants more time (extends remaining); negative removes it.
    AdjustTimer { delta_ms: i64 },

    // Cue movement
    NextCue,
    PrevCue,
    JumpToCue { id: SegmentId },
    JumpToIndex { index: usize },

    // TRT
    StartTrt,
    PauseTrt,
    /// Reset TRT. In Show Mode, requires `confirm: true`.
    ResetTrt {
        #[serde(default)]
        confirm: bool,
    },
    SetTrtMode { mode: TrtMode },
    /// Pause speaker timer AND TRT together.
    PauseAll,

    // Messaging / display control
    SetMessage {
        text: String,
        #[serde(default)]
        flash: bool,
        #[serde(default)]
        auto_clear_ms: Option<u64>,
    },
    /// Send preset message `n` (1-based, from project settings). Resolved in
    /// the engine — the only place the presets authoritatively live — so OSC
    /// and remote surfaces need no settings knowledge. Unknown n is a no-op.
    MessagePreset { n: u32 },
    ClearMessage,
    Blackout { on: bool },
    FlashDisplays,

    // Rundown editing (commands too, so remote UIs and undo share the path)
    UpsertSegment {
        segment: Segment,
        #[serde(default)]
        at: Option<usize>,
    },
    RemoveSegment { id: SegmentId },
    MoveSegment { id: SegmentId, to: usize },
    SetRundown { rundown: Rundown },

    // Configuration
    SetTheme { theme: Theme },
    SetDefaultThresholds { thresholds: Thresholds },
    SetAutoStart { on: bool },
    SetSchedulePolicy { policy: SchedulePolicy },
    /// Arm/disarm Show Mode (session authority; not part of the project doc).
    SetShowMode { mode: ShowMode },
    UpsertLayout { layout: Layout },
    RemoveLayout { id: String },
    AssignLayout { window: String, layout_id: String },
    SetOutputs { outputs: Vec<crate::project::OutputConfig> },
    LoadProject { project: Project },
}

/// Where a command came from — logged for backstage accountability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandSource {
    OperatorUi,
    Keyboard,
    HttpApi,
    WebSocket,
    Osc,
    System,
}
