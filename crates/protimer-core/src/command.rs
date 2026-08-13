use crate::layout::{Layout, Theme};
use crate::project::Project;
use crate::rundown::{Rundown, Segment, SegmentId, Thresholds};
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
    ResetTimer,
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
    ResetTrt,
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
