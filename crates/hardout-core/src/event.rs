use crate::snapshot::Phase;
use serde::{Deserialize, Serialize};

/// Notable state transitions, surfaced in the operator activity log.
/// Display state itself travels in `StateSnapshot`, not events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    TimerStarted,
    TimerPaused,
    TimerReset,
    /// The live segment's time ran out while its timer was running.
    TimeUp,
    TimerAdjusted {
        delta_ms: i64,
    },
    PhaseChanged {
        phase: Phase,
    },
    CueChanged {
        index: Option<usize>,
    },
    TrtStarted,
    TrtPaused,
    TrtReset,
    MessageSet {
        text: String,
    },
    MessageCleared,
    BlackoutChanged {
        on: bool,
    },
    Flash,
    RundownChanged,
    ThemeChanged,
    LayoutsChanged,
    /// Draft saved or discarded — live outputs are unaffected (`layout_rev`
    /// does not bump).
    LayoutDraftChanged,
    OutputsChanged,
    ProjectLoaded,
    ShowModeChanged {
        mode: crate::snapshot::ShowMode,
    },
    /// Structural/destructive command blocked while Show Mode is armed.
    CommandRejected {
        reason: String,
    },
}
