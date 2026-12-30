//! The crew view: the whole rundown with start times that move when the show
//! does. Read-only, for backstage phones and tablets on the LAN.
//!
//! All times are ms since midnight on the show day, the unit
//! [`TimeOfDay`](crate::TimeOfDay) speaks, so a phone's own clock and time
//! zone never matter.

use crate::rundown::{Rundown, Segment, SegmentId};
use crate::snapshot::{Phase, ShowMode};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrewStatus {
    /// Was on stage, or was jumped over: behind the current cue.
    Past,
    /// The current cue, but its timer has not been started.
    Standby,
    /// The current cue, started (possibly paused).
    Live,
    Upcoming,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrewItem {
    pub id: SegmentId,
    pub title: String,
    pub presenter: String,
    pub planned_ms: u64,
    /// The length in the plan; differs once the item is cut.
    pub original_ms: u64,
    /// Cut from the show altogether.
    pub dropped: bool,
    pub status: CrewStatus,
    /// Holds its scheduled time whatever runs long before it.
    pub anchor: bool,
    /// The plan: the scheduled start, or the end of the item before it.
    /// `None` until the rundown's first scheduled start.
    pub planned_start_ms: Option<i64>,
    /// Best current estimate. `None` once the item has started.
    pub expected_start_ms: Option<i64>,
    /// Best current estimate. `None` once the item is past.
    pub expected_end_ms: Option<i64>,
    /// Anchors only: how much the items before it must lose to make its
    /// time. 0 when it fits.
    pub cut_needed_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrewTimer {
    pub remaining_ms: i64,
    pub running: bool,
    pub phase: Phase,
}

/// Everything the crew page shows. Deliberately carries no segment notes:
/// operators write those for themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrewView {
    pub show: String,
    pub now_ms: Option<i64>,
    pub show_mode: ShowMode,
    /// The current cue's clock; `None` before the first cue.
    pub timer: Option<CrewTimer>,
    /// How late the next start is (negative = early), or the end of the show
    /// once nothing is left to start. `None` without a plan to compare with.
    pub late_ms: Option<i64>,
    pub planned_end_ms: Option<i64>,
    pub expected_end_ms: Option<i64>,
    pub items: Vec<CrewItem>,
}

/// The current cue, as the projection needs it.
#[derive(Debug, Clone, Copy)]
pub struct CurrentCue {
    pub index: usize,
    /// Started at some point, even if now paused.
    pub started: bool,
    pub remaining_ms: i64,
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// The part of a segment the projection needs, in ms.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slot {
    /// The length the plan was made with.
    pub original: i64,
    pub planned: i64,
    pub scheduled: Option<i64>,
    /// A hard anchor that can hold.
    pub anchor: bool,
    pub dropped: bool,
}

impl Slot {
    /// The time it is expected to take.
    pub fn length(&self) -> i64 {
        if self.dropped {
            0
        } else {
            self.planned
        }
    }
}

impl From<&Segment> for Slot {
    fn from(seg: &Segment) -> Self {
        Self {
            original: ms(seg.baseline()),
            planned: ms(seg.planned),
            scheduled: seg.scheduled_start.map(|t| t.as_ms()),
            anchor: seg.is_hard_anchor(),
            dropped: seg.dropped,
        }
    }
}

/// Where one segment falls. See [`CrewItem`] for the fields they share.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Times {
    pub status: CrewStatus,
    pub planned_start: Option<i64>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// Anchors ahead only: how far what comes before runs past its start
    /// (negative = time to spare).
    pub over_ms: Option<i64>,
}

/// Project every start and end from where the show is right now.
///
/// - An item follows straight on from the one before it, but never starts
///   before its own scheduled time: gaps in the plan absorb lateness.
/// - A hard anchor starts on time regardless; what doesn't fit before it is
///   reported as `over_ms`.
/// - Nothing is expected in the past: an overrunning or paused item pushes
///   the rest along with the clock.
/// - Before the first cue the plan stands, unless the show is `armed` and
///   its start time has gone by.
/// - The plan keeps the original lengths; the estimate uses the current ones
///   and passes over dropped items.
///
/// `now_ms` is `None` when the caller has no wall clock; only the plan is
/// filled in then.
pub(crate) fn project_slots(
    slots: &[Slot],
    current: Option<CurrentCue>,
    now_ms: Option<i64>,
    armed: bool,
) -> Vec<Times> {
    // Where the previous item ends, by the plan and by the estimate.
    let mut plan_end: Option<i64> = None;
    let mut expected_end: Option<i64> = None;

    slots
        .iter()
        .enumerate()
        .map(|(idx, slot)| {
            let scheduled = slot.scheduled;
            let planned_start = scheduled.or(plan_end);
            plan_end = planned_start.map(|t| t.saturating_add(slot.original));

            let status = match current {
                Some(c) if idx < c.index => CrewStatus::Past,
                Some(c) if idx == c.index && c.started => CrewStatus::Live,
                Some(c) if idx == c.index => CrewStatus::Standby,
                _ => CrewStatus::Upcoming,
            };
            if slot.dropped && status == CrewStatus::Upcoming {
                return Times {
                    status,
                    planned_start,
                    start: None,
                    end: None,
                    over_ms: None,
                };
            }

            let mut over_ms = None;
            let start = now_ms.and_then(|now| match status {
                CrewStatus::Past | CrewStatus::Live => None,
                CrewStatus::Standby => Some(scheduled.unwrap_or(now).max(now)),
                CrewStatus::Upcoming if current.is_none() && !armed => planned_start,
                CrewStatus::Upcoming => {
                    let start = match (expected_end, scheduled) {
                        (Some(prev), Some(at)) if slot.anchor => {
                            over_ms = Some(prev.saturating_sub(at));
                            Some(at)
                        }
                        (Some(prev), Some(at)) => Some(prev.max(at)),
                        (prev, at) => prev.or(at),
                    };
                    start.map(|t| t.max(now))
                }
            });
            let left = current.map_or(0, |c| c.remaining_ms.max(0));
            let end = match status {
                CrewStatus::Past => None,
                CrewStatus::Live => now_ms.map(|t| t.saturating_add(left)),
                CrewStatus::Standby => start.map(|t| t.saturating_add(left)),
                CrewStatus::Upcoming => start.map(|t| t.saturating_add(slot.planned)),
            };
            expected_end = end;
            Times {
                status,
                planned_start,
                start,
                end,
                over_ms,
            }
        })
        .collect()
}

/// The rundown as the crew sees it, timed by [`project_slots`].
pub fn project_times(
    rundown: &Rundown,
    current: Option<CurrentCue>,
    now_ms: Option<i64>,
    armed: bool,
) -> Vec<CrewItem> {
    let slots: Vec<Slot> = rundown.segments.iter().map(Slot::from).collect();
    project_slots(&slots, current, now_ms, armed)
        .into_iter()
        .zip(&rundown.segments)
        .map(|(times, seg)| CrewItem {
            id: seg.id,
            title: seg.title.clone(),
            presenter: seg.presenter.clone(),
            planned_ms: seg.planned.as_millis() as u64,
            original_ms: seg.baseline().as_millis() as u64,
            dropped: seg.dropped,
            status: times.status,
            anchor: seg.is_hard_anchor(),
            planned_start_ms: times.planned_start,
            expected_start_ms: times.start,
            expected_end_ms: times.end,
            cut_needed_ms: times.over_ms.unwrap_or(0).max(0),
        })
        .collect()
}

impl CrewView {
    pub fn new(
        show: String,
        show_mode: ShowMode,
        timer: Option<CrewTimer>,
        now_ms: Option<i64>,
        items: Vec<CrewItem>,
    ) -> Self {
        let planned_end_ms = items.last().and_then(|i| {
            i.planned_start_ms
                .map(|t| t.saturating_add(i.original_ms as i64))
        });
        // The last item may be dropped, which leaves the end to those before.
        let expected_end_ms = items.iter().rev().find_map(|i| i.expected_end_ms);
        let late = |expected: Option<i64>, planned: Option<i64>| Some(expected? - planned?);
        let late_ms = match items
            .iter()
            .filter(|i| !i.dropped)
            .find(|i| matches!(i.status, CrewStatus::Standby | CrewStatus::Upcoming))
        {
            Some(next) => late(next.expected_start_ms, next.planned_start_ms),
            None => late(expected_end_ms, planned_end_ms),
        };
        Self {
            show,
            now_ms,
            show_mode,
            timer,
            late_ms,
            planned_end_ms,
            expected_end_ms,
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundown::TimeOfDay;

    fn at(h: i64, m: i64) -> i64 {
        (h * 60 + m) * 60_000
    }
    fn mins(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }
    fn tod(h: u32, m: u32) -> TimeOfDay {
        TimeOfDay::from_minutes(h * 60 + m)
    }
    /// 09:00 Open 15m, Keynote 45m (follows on), 10:15 Break 15m after a
    /// 15-minute gap, 10:30 anchored Satellite 30m, Close 10m.
    fn day() -> Rundown {
        Rundown {
            segments: vec![
                Segment::new("Open", mins(15)).at(tod(9, 0)),
                Segment::new("Keynote", mins(45)),
                Segment::new("Break", mins(15)).at(tod(10, 15)),
                Segment::new("Satellite", mins(30))
                    .at(tod(10, 30))
                    .anchored(),
                Segment::new("Close", mins(10)),
            ],
        }
    }
    fn live(index: usize, remaining_min: i64) -> Option<CurrentCue> {
        Some(CurrentCue {
            index,
            started: true,
            remaining_ms: remaining_min * 60_000,
        })
    }
    fn starts(items: &[CrewItem]) -> Vec<Option<i64>> {
        items.iter().map(|i| i.expected_start_ms).collect()
    }
    fn view(items: Vec<CrewItem>) -> CrewView {
        CrewView::new("Day".into(), ShowMode::Show, None, None, items)
    }

    #[test]
    fn before_the_show_the_plan_stands_until_armed_and_late() {
        let plan = vec![
            Some(at(9, 0)),
            Some(at(9, 15)),
            Some(at(10, 15)),
            Some(at(10, 30)),
            Some(at(11, 0)),
        ];
        // Building the rundown the evening before is not "nine hours late".
        let items = project_times(&day(), None, Some(at(18, 0)), false);
        assert_eq!(starts(&items), plan);
        assert_eq!(view(items).late_ms, Some(0));
        // Armed and early: still the plan.
        let items = project_times(&day(), None, Some(at(8, 40)), true);
        assert_eq!(starts(&items), plan);
        // Armed and holding the doors.
        let items = project_times(&day(), None, Some(at(9, 5)), true);
        assert_eq!(
            starts(&items)[..3],
            [Some(at(9, 5)), Some(at(9, 20)), Some(at(10, 15))]
        );
        assert_eq!(view(items).late_ms, Some(5 * 60_000));
    }

    #[test]
    fn lateness_moves_later_starts_and_gaps_absorb_it() {
        // 09:22, Open should have ended 09:15 and still has 3 minutes.
        let items = project_times(&day(), live(0, 3), Some(at(9, 22)), true);
        assert_eq!(items[0].status, CrewStatus::Live);
        assert_eq!(items[0].expected_end_ms, Some(at(9, 25)));
        // Keynote ends 10:10, inside the gap, so Break is back on time.
        assert_eq!(
            starts(&items),
            [
                None,
                Some(at(9, 25)),
                Some(at(10, 15)),
                Some(at(10, 30)),
                Some(at(11, 0))
            ]
        );
        assert_eq!(view(items).late_ms, Some(10 * 60_000));
    }

    #[test]
    fn overtime_and_pause_push_starts_along_with_the_clock() {
        for (now, remaining) in [(at(9, 18), -3), (at(9, 30), 0)] {
            let items = project_times(&day(), live(0, remaining), Some(now), true);
            assert_eq!(items[1].expected_start_ms, Some(now));
        }
    }

    #[test]
    fn an_anchor_keeps_its_time_and_reports_the_cut() {
        // Keynote has 25 minutes left at 10:00, so Break runs 10:25-10:40
        // into the 10:30 satellite window.
        let items = project_times(&day(), live(1, 25), Some(at(10, 0)), true);
        assert_eq!(items[2].expected_start_ms, Some(at(10, 25)));
        assert_eq!(items[3].expected_start_ms, Some(at(10, 30)));
        assert_eq!(items[3].cut_needed_ms, 10 * 60_000);
        assert_eq!(items[4].expected_start_ms, Some(at(11, 0)));
        assert_eq!(items[4].cut_needed_ms, 0);
        // An anchor whose time has gone by can only start now.
        let items = project_times(&day(), live(2, 5), Some(at(10, 40)), true);
        assert_eq!(items[3].expected_start_ms, Some(at(10, 40)));
        assert_eq!(items[3].cut_needed_ms, 15 * 60_000);
    }

    #[test]
    fn running_early_never_pulls_a_scheduled_item_forward() {
        // Open wrapped at 09:10: Keynote follows on, Break waits for 10:15.
        let items = project_times(&day(), live(1, 45), Some(at(9, 10)), true);
        assert_eq!(items[1].expected_end_ms, Some(at(9, 55)));
        assert_eq!(items[2].expected_start_ms, Some(at(10, 15)));
        let items = project_times(&day(), live(0, 0), Some(at(9, 10)), true);
        assert_eq!(items[1].expected_start_ms, Some(at(9, 10)));
        assert_eq!(view(items).late_ms, Some(-5 * 60_000));
    }

    #[test]
    fn a_cue_on_standby_waits_for_its_time() {
        let standby = |remaining_min: i64| {
            Some(CurrentCue {
                index: 0,
                started: false,
                remaining_ms: remaining_min * 60_000,
            })
        };
        let items = project_times(&day(), standby(15), Some(at(8, 50)), true);
        assert_eq!(items[0].status, CrewStatus::Standby);
        assert_eq!(items[0].expected_start_ms, Some(at(9, 0)));
        // Five minutes added before the start still count.
        let items = project_times(&day(), standby(20), Some(at(9, 4)), true);
        assert_eq!(items[0].expected_start_ms, Some(at(9, 4)));
        assert_eq!(items[1].expected_start_ms, Some(at(9, 24)));
    }

    #[test]
    fn the_last_item_reports_the_end_of_the_show() {
        let items = project_times(&day(), live(4, 4), Some(at(11, 10)), true);
        assert!(items[..4].iter().all(|i| i.status == CrewStatus::Past));
        let v = view(items);
        assert_eq!(v.planned_end_ms, Some(at(11, 10)));
        assert_eq!(v.expected_end_ms, Some(at(11, 14)));
        assert_eq!(v.late_ms, Some(4 * 60_000));
    }

    #[test]
    fn a_rundown_without_times_projects_only_once_running() {
        let plain = Rundown {
            segments: vec![Segment::new("A", mins(10)), Segment::new("B", mins(5))],
        };
        for armed in [false, true] {
            let items = project_times(&plain, None, Some(at(9, 0)), armed);
            assert_eq!(starts(&items), [None, None]);
        }
        let items = project_times(&plain, live(0, 6), Some(at(9, 4)), true);
        assert_eq!(items[1].expected_start_ms, Some(at(9, 10)));
        assert_eq!(items[1].planned_start_ms, None);
        assert_eq!(view(items).late_ms, None);
    }

    #[test]
    fn no_clock_and_absurd_durations_are_harmless() {
        let items = project_times(&day(), live(1, 5), None, true);
        assert!(items.iter().all(|i| i.expected_end_ms.is_none()));
        assert_eq!(items[2].planned_start_ms, Some(at(10, 15)));

        let huge = Rundown {
            segments: vec![
                Segment::new("A", Duration::MAX).at(tod(9, 0)),
                Segment::new("B", Duration::MAX),
            ],
        };
        let items = project_times(&huge, live(0, 1), Some(at(9, 0)), true);
        assert_eq!(items[1].expected_end_ms, Some(i64::MAX));
        view(items);
        assert!(view(vec![]).items.is_empty());
    }
}
