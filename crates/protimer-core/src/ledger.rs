//! Immutable segment-run ledger: an append-only record of every time a
//! segment held the stage. Going backward or repeating never erases what
//! already happened — outcomes are facts and never mutate. "Replacement"
//! semantics (re-running a segment) are DERIVED: the latest run per segment
//! is the effective one for schedule math.

use crate::project::SchedulePolicy;
use crate::rundown::{Rundown, SegmentId};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunId(pub Uuid);

impl RunId {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    /// Currently on stage.
    Live,
    /// Advanced past with time on the clock (Next / Jump away).
    Completed,
    /// Left via PrevCue — the operator went back; time not counted.
    Abandoned,
    /// Entered but advanced past untouched (zero elapsed, never started).
    Skipped,
}

/// One occurrence of a segment holding the stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentRun {
    pub run_id: RunId,
    pub segment_id: SegmentId,
    /// Denormalized for post-show reporting (survives rundown edits).
    pub title: String,
    #[serde(with = "crate::ms")]
    pub planned: Duration,
    /// Elapsed while this run held the stage; stamped when the run closes
    /// (zero while `Live` — the live clock is authoritative until then).
    #[serde(with = "crate::ms")]
    pub actual: Duration,
    pub outcome: RunOutcome,
    /// Wall-clock stamps (epoch ms); 0 / None when no wall clock was known
    /// (deterministic tests).
    pub started_wall_ms: u64,
    pub ended_wall_ms: Option<u64>,
}

/// Schedule diff in ms over the ledger: positive = behind, negative = ahead.
///
/// For each segment still present in the rundown, only its LATEST run is
/// effective (a newer occurrence supersedes older ones by existing — nothing
/// is deleted):
/// - `Live`      -> `max(0, current_elapsed − planned)`: under-run isn't
///                  banked until the operator advances.
/// - `Completed` -> `actual − planned`.
/// - `Abandoned` -> 0 (both policies).
/// - `Skipped`   -> Flexible: 0; Fixed: `+planned`.
/// - no run, index &lt; current cue (jumped over) -> Flexible: 0; Fixed: `+planned`.
/// Runs of segments no longer in the rundown are retained as history but
/// contribute nothing: the plan changed, and diff measures the current plan.
pub fn compute_diff(
    ledger: &[SegmentRun],
    rundown: &Rundown,
    current_elapsed: Option<Duration>,
    policy: SchedulePolicy,
    current_index: Option<usize>,
) -> i64 {
    rundown
        .segments
        .iter()
        .enumerate()
        .map(|(idx, seg)| {
            let planned = seg.planned.as_millis() as i64;
            let latest = ledger.iter().rev().find(|r| r.segment_id == seg.id);
            match latest {
                Some(run) => match run.outcome {
                    RunOutcome::Live => {
                        let elapsed = current_elapsed.unwrap_or_default().as_millis() as i64;
                        (elapsed - planned).max(0)
                    }
                    RunOutcome::Completed => {
                        run.actual.as_millis() as i64 - planned
                    }
                    RunOutcome::Abandoned => 0,
                    RunOutcome::Skipped => match policy {
                        SchedulePolicy::FlexibleRundown => 0,
                        SchedulePolicy::FixedSchedule => planned,
                    },
                },
                None => {
                    // Jumped-over: operator has advanced past this slot.
                    let past = current_index.is_some_and(|ci| idx < ci);
                    match (policy, past) {
                        (SchedulePolicy::FixedSchedule, true) => planned,
                        _ => 0,
                    }
                }
            }
        })
        .sum()
}

/// The effective (latest) closed run per segment — what the operator sees as
/// "the actual" for a segment. Live runs are excluded; the ticking clock is
/// authoritative for those.
pub fn effective_actuals(ledger: &[SegmentRun]) -> Vec<&SegmentRun> {
    let mut out: Vec<&SegmentRun> = Vec::new();
    for run in ledger.iter().rev() {
        if run.outcome == RunOutcome::Live {
            continue;
        }
        if out.iter().any(|r| r.segment_id == run.segment_id) {
            continue;
        }
        out.push(run);
    }
    out.reverse();
    out
}
