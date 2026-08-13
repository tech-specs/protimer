use crate::rundown::{SegmentRecord, Thresholds};
use crate::snapshot::Phase;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Monotonic "accumulated + anchor" timer. Pause-safe by construction:
/// elapsed time is always recomputed from the anchor, never ticked.
#[derive(Debug, Clone, Default)]
pub struct SpeakerTimer {
    accumulated: Duration,
    running_since: Option<Instant>,
    /// Net operator adjustment in ms. Positive grants the speaker more time
    /// (increases remaining); it does not alter elapsed time or schedule diff.
    adjustment_ms: i64,
}

impl SpeakerTimer {
    pub fn start(&mut self, now: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        if let Some(anchor) = self.running_since.take() {
            self.accumulated += now.saturating_duration_since(anchor);
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    pub fn adjust(&mut self, delta_ms: i64) {
        self.adjustment_ms += delta_ms;
    }

    pub fn adjustment_ms(&self) -> i64 {
        self.adjustment_ms
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        match self.running_since {
            Some(anchor) => self.accumulated + now.saturating_duration_since(anchor),
            None => self.accumulated,
        }
    }

    /// Signed remaining ms against an allotted duration; negative = overtime.
    /// Operator adjustments extend/shrink the effective allotment.
    pub fn remaining_ms(&self, allotted: Duration, now: Instant) -> i64 {
        allotted.as_millis() as i64 + self.adjustment_ms - self.elapsed(now).as_millis() as i64
    }

    /// Restore from persisted runtime state (crash recovery).
    pub fn restore(accumulated: Duration, adjustment_ms: i64) -> Self {
        Self {
            accumulated,
            running_since: None,
            adjustment_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TrtMode {
    /// TRT counts up from zero.
    CountUp,
    /// TRT counts down from a fixed show length.
    CountDown {
        #[serde(with = "crate::ms")]
        from: Duration,
    },
}

impl Default for TrtMode {
    fn default() -> Self {
        TrtMode::CountUp
    }
}

/// Total-run-time clock. Same accumulated+anchor pattern as `SpeakerTimer`,
/// runs independently of the per-segment timer.
#[derive(Debug, Clone, Default)]
pub struct ShowClock {
    accumulated: Duration,
    running_since: Option<Instant>,
    pub mode: TrtMode,
}

impl ShowClock {
    pub fn with_mode(mode: TrtMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    pub fn start(&mut self, now: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        if let Some(anchor) = self.running_since.take() {
            self.accumulated += now.saturating_duration_since(anchor);
        }
    }

    pub fn reset(&mut self) {
        let mode = self.mode;
        *self = Self {
            mode,
            ..Self::default()
        };
    }

    pub fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        match self.running_since {
            Some(anchor) => self.accumulated + now.saturating_duration_since(anchor),
            None => self.accumulated,
        }
    }

    /// Signed remaining ms when in countdown mode; `None` when counting up.
    pub fn remaining_ms(&self, now: Instant) -> Option<i64> {
        match self.mode {
            TrtMode::CountUp => None,
            TrtMode::CountDown { from } => {
                Some(from.as_millis() as i64 - self.elapsed(now).as_millis() as i64)
            }
        }
    }

    pub fn restore(accumulated: Duration, mode: TrtMode) -> Self {
        Self {
            accumulated,
            running_since: None,
            mode,
        }
    }
}

/// Schedule diff in ms: positive = behind schedule, negative = ahead.
///
/// `diff = Σ completed (actual − planned) + max(0, current_elapsed − current_planned)`
///
/// Time a speaker is "under" is not banked until the operator advances the cue —
/// you can't count time a speaker hasn't given back yet. This makes diff
/// monotone non-decreasing while a segment runs. Skipped segments (advanced past
/// with zero elapsed) get no record and contribute nothing: the plan shrinks.
pub fn compute_diff(
    records: &[SegmentRecord],
    current_planned: Option<Duration>,
    current_elapsed: Option<Duration>,
) -> i64 {
    let completed: i64 = records
        .iter()
        .map(|r| r.actual.as_millis() as i64 - r.planned.as_millis() as i64)
        .sum();
    let current_over = match (current_planned, current_elapsed) {
        (Some(planned), Some(elapsed)) => {
            (elapsed.as_millis() as i64 - planned.as_millis() as i64).max(0)
        }
        _ => 0,
    };
    completed + current_over
}

/// Engine-side phase so every display agrees on color state.
pub fn compute_phase(remaining_ms: i64, thresholds: Thresholds) -> Phase {
    if remaining_ms < 0 {
        Phase::Overtime
    } else if remaining_ms <= thresholds.red_remaining.as_millis() as i64 {
        Phase::Red
    } else if remaining_ms <= thresholds.amber_remaining.as_millis() as i64 {
        Phase::Amber
    } else {
        Phase::Green
    }
}
