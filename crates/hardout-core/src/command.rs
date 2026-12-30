use crate::layout::{Layout, Theme};
use crate::project::{Project, SchedulePolicy};
use crate::recovery::Cut;
use crate::rundown::{Rundown, Segment, SegmentId, Thresholds};
use crate::snapshot::ShowMode;
use crate::timer::TrtMode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
    AdjustTimer {
        delta_ms: i64,
    },

    // Cue movement
    NextCue,
    PrevCue,
    JumpToCue {
        id: SegmentId,
    },
    JumpToIndex {
        index: usize,
    },

    // TRT
    StartTrt,
    PauseTrt,
    /// Reset TRT. In Show Mode, requires `confirm: true`.
    ResetTrt {
        #[serde(default)]
        confirm: bool,
    },
    SetTrtMode {
        mode: TrtMode,
    },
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
    MessagePreset {
        n: u32,
    },
    ClearMessage,
    Blackout {
        on: bool,
    },
    FlashDisplays,

    // Rundown editing (commands too, so remote UIs and undo share the path)
    UpsertSegment {
        segment: Segment,
        #[serde(default)]
        at: Option<usize>,
    },
    RemoveSegment {
        id: SegmentId,
    },
    MoveSegment {
        id: SegmentId,
        to: usize,
    },
    SetRundown {
        rundown: Rundown,
    },
    /// Add imported segments after the existing ones, leaving the live one be.
    AppendSegments {
        segments: Vec<Segment>,
    },

    // Configuration
    SetTheme {
        theme: Theme,
    },
    SetDefaultThresholds {
        thresholds: Thresholds,
    },
    SetAutoStart {
        on: bool,
    },
    SetSchedulePolicy {
        policy: SchedulePolicy,
    },
    /// Allowed in Show Mode: a bell nobody wanted must be easy to silence.
    SetTimeUpBell {
        on: bool,
    },

    // Getting back on time. Allowed in Show Mode, the one change to the
    // rundown that is: during the show is when it is needed.
    /// Make these cuts, if the rundown and the cue are still what they were
    /// worked out for.
    ApplyRecovery {
        stamp: Uuid,
        cuts: Vec<Cut>,
    },
    /// A show lead asks for these cuts. Waits for the operator, unless
    /// [`Command::SetLeadApplies`] is on.
    RequestRecovery {
        stamp: Uuid,
        cuts: Vec<Cut>,
        by: String,
    },
    DeclineRecovery,
    /// Take back the last cuts, for segments that have not started since.
    UndoRecovery,
    /// Give every segment ahead its original length, and bring back dropped
    /// ones.
    RestoreOriginals,
    /// Let a show lead's choice apply without asking the operator.
    SetLeadApplies {
        on: bool,
    },

    /// Arm/disarm Show Mode (session authority; not part of the project doc).
    SetShowMode {
        mode: ShowMode,
    },
    UpsertLayout {
        layout: Layout,
    },
    /// Promote a draft layout to published. Live displays refetch on the
    /// resulting `layout_rev` bump. Blocked while Show Mode is armed.
    PublishLayout {
        id: String,
    },
    /// Drop unpublished editor work for `id` without touching the published
    /// layout (if any).
    DiscardLayoutDraft {
        id: String,
    },
    RemoveLayout {
        id: String,
    },
    AssignLayout {
        window: String,
        layout_id: String,
    },
    SetOutputs {
        outputs: Vec<crate::project::OutputConfig>,
    },
    LoadProject {
        project: Project,
    },
}

impl Command {
    /// True when applying this command mutates the project DOCUMENT
    /// (rundown/theme/layouts/outputs/settings) rather than only runtime
    /// show state (clocks, cue position, messages, blackout). Persistence
    /// uses this to decide between a full project+assets write and a cheap
    /// runtime-only checkpoint — a timer Start must never cost a re-zip of
    /// every logo. Exhaustive on purpose: a new command variant must make
    /// this decision explicitly.
    pub fn mutates_document(&self) -> bool {
        use Command::*;
        match self {
            StartTimer
            | PauseTimer
            | ToggleTimer
            | ResetTimer { .. }
            | AdjustTimer { .. }
            | NextCue
            | PrevCue
            | JumpToCue { .. }
            | JumpToIndex { .. }
            | StartTrt
            | PauseTrt
            | ResetTrt { .. }
            | PauseAll
            | SetMessage { .. }
            | MessagePreset { .. }
            | ClearMessage
            | Blackout { .. }
            | FlashDisplays
            | DeclineRecovery
            | SetShowMode { .. } => false,
            // SetTrtMode also flips the live clock mode, but it persists into
            // project settings — document.
            SetTrtMode { .. }
            | UpsertSegment { .. }
            | RemoveSegment { .. }
            | MoveSegment { .. }
            | SetRundown { .. }
            | AppendSegments { .. }
            | SetTheme { .. }
            | SetDefaultThresholds { .. }
            | SetAutoStart { .. }
            | SetSchedulePolicy { .. }
            | SetTimeUpBell { .. }
            | ApplyRecovery { .. }
            | RequestRecovery { .. } // may apply right away
            | UndoRecovery
            | RestoreOriginals
            | SetLeadApplies { .. }
            | UpsertLayout { .. }
            | PublishLayout { .. }
            | DiscardLayoutDraft { .. }
            | RemoveLayout { .. }
            | AssignLayout { .. }
            | SetOutputs { .. }
            | LoadProject { .. } => true,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_vs_runtime_classification() {
        // Transport/live control is runtime-only — a Start/Next/message must
        // never force a full project+assets write.
        for cmd in [
            Command::StartTimer,
            Command::ToggleTimer,
            Command::NextCue,
            Command::AdjustTimer { delta_ms: 60_000 },
            Command::PauseAll,
            Command::SetMessage {
                text: "WRAP".into(),
                flash: true,
                auto_clear_ms: None,
            },
            Command::MessagePreset { n: 1 },
            Command::Blackout { on: true },
            Command::SetShowMode {
                mode: crate::snapshot::ShowMode::Show,
            },
        ] {
            assert!(!cmd.mutates_document(), "{cmd:?} must be runtime-only");
        }
        // Anything that lands in `project` (including settings) is document.
        for cmd in [
            Command::SetRundown {
                rundown: Rundown::default(),
            },
            Command::SetAutoStart { on: true },
            Command::SetSchedulePolicy {
                policy: SchedulePolicy::FixedSchedule,
            },
            Command::SetTrtMode {
                mode: TrtMode::CountUp,
            },
            Command::SetOutputs { outputs: vec![] },
            Command::LoadProject {
                project: Project::default(),
            },
        ] {
            assert!(cmd.mutates_document(), "{cmd:?} must be document");
        }
    }
}
