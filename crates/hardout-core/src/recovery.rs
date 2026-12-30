//! Getting back on time: what must still be met, how to win the minutes back,
//! and what a given set of cuts would achieve.
//!
//! Everything here only looks and calculates. [`Engine`](crate::Engine) checks
//! and applies the cuts a person picks.

use crate::crew::{project_slots, CurrentCue, Slot, Times};
use crate::rundown::{Rundown, Segment, SegmentId};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::time::Duration;
use uuid::Uuid;

const MINUTE: i64 = 60_000;
/// Suggestions never leave an item shorter than this.
const SHORTEST_SUGGESTED: i64 = 5 * MINUTE;
/// A person cutting by hand may go this far.
const SHORTEST_BY_HAND: i64 = MINUTE;
/// No show is two days late. Keeps a mistyped length from stalling the clock.
const MOST_MINUTES: i64 = 2 * 24 * 60;
/// Less than this over is on time. Half a minute, so that cutting whole minutes
/// rounds to the nearest one: a clock that is a millisecond off must not cost
/// a speaker a minute.
const TOLERANCE: i64 = MINUTE / 2;

/// One change to an upcoming item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub id: SegmentId,
    /// The new length. Ignored when the item is dropped.
    #[serde(rename = "planned_ms", with = "crate::ms")]
    pub planned: Duration,
    pub dropped: bool,
}

/// Something the show is about to miss.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    /// The item with the fixed start; `None` for the end of the show.
    pub anchor: Option<SegmentId>,
    /// Its title; empty for the end of the show.
    pub title: String,
    /// When it is due, if the rundown has times.
    pub at_ms: Option<i64>,
    /// How far it is missed; negative is time to spare.
    pub over_ms: i64,
}

/// An item that may be cut to meet one of the goals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryItem {
    pub id: SegmentId,
    pub title: String,
    pub planned_ms: u64,
    pub can_drop: bool,
}

impl From<&Segment> for RecoveryItem {
    fn from(seg: &Segment) -> Self {
        Self {
            id: seg.id,
            title: seg.title.clone(),
            planned_ms: seg.planned.as_millis() as u64,
            can_drop: !seg.is_hard_anchor(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    /// Everything gives up about the same share of its length.
    TrimEvenly,
    /// The longest items give up the time, as few of them as possible.
    FewestChanges,
    /// The shortest item that is enough by itself goes.
    DropOne,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryOption {
    pub kind: OptionKind,
    pub cuts: Vec<Cut>,
    /// The same goals, as they would stand after these cuts.
    pub goals: Vec<Goal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Waiting,
    Accepted,
    Declined,
    /// The show moved on before the operator answered.
    Lapsed,
}

/// What a show lead asked the operator to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRequest {
    /// The name as typed by whoever asked, or empty: only their role is
    /// certain.
    pub by: String,
    /// The items to be cut, as they were when asked.
    pub items: Vec<RecoveryItem>,
    pub cuts: Vec<Cut>,
    pub status: RequestStatus,
}

/// Everything the operator's panel and the lead's page show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryView {
    /// Changes whenever the rundown or the current cue does. Cuts are only
    /// accepted with the stamp they were worked out for.
    pub stamp: Uuid,
    /// What will be missed; empty when the show is on time.
    pub goals: Vec<Goal>,
    pub items: Vec<RecoveryItem>,
    pub options: Vec<RecoveryOption>,
    pub request: Option<RecoveryRequest>,
    /// A show lead's choice applies without asking the operator.
    pub lead_applies: bool,
    pub can_undo: bool,
    /// Something ahead is still shorter than planned, or dropped.
    pub can_restore: bool,
}

/// How an item was before a cut, to put it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uncut {
    pub id: SegmentId,
    #[serde(with = "crate::ms")]
    pub planned: Duration,
    #[serde(with = "crate::opt_ms")]
    pub original_planned: Option<Duration>,
    pub dropped: bool,
}

/// Where the show stands, as far as winning back time is concerned.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Situation<'a> {
    pub rundown: &'a Rundown,
    pub current: Option<CurrentCue>,
    pub now_ms: Option<i64>,
    pub armed: bool,
    /// How late the current cue will end by durations alone, for rundowns
    /// without any scheduled start.
    pub behind_ms: i64,
}

/// A goal with the items in front of it.
struct Window {
    /// Index of the anchor; `None` for the end of the show.
    anchor: Option<usize>,
    at_ms: Option<i64>,
    over_ms: i64,
    items: Range<usize>,
}

/// An item being trimmed; lengths in ms, cuts in whole minutes.
struct Trim {
    index: usize,
    length: i64,
    max: i64,
    cut: i64,
}

/// Chooses who gives up the next minute, from the items that still can, given
/// how many minutes are left to win. Between equals the later item goes first:
/// earlier speakers are nearer to walking on and have less time to adapt.
type Pick = fn(&[(usize, &Trim)], i64) -> Option<usize>;

/// Whoever is furthest below their share, by length, of all the minutes these
/// items give up. Minute by minute, this rounds shares by largest remainder.
fn evenly(free: &[(usize, &Trim)], left: i64) -> Option<usize> {
    let minutes = i128::from(left + free.iter().map(|(_, t)| t.cut).sum::<i64>());
    let total: i128 = free.iter().map(|(_, t)| i128::from(t.length)).sum();
    free.iter()
        .max_by_key(|(_, t)| {
            let below = minutes * i128::from(t.length) - i128::from(t.cut) * total;
            (below, t.index)
        })
        .map(|&(i, _)| i)
}

fn longest(free: &[(usize, &Trim)], _left: i64) -> Option<usize> {
    free.iter()
        .max_by_key(|(_, t)| (t.length, t.index))
        .map(|&(i, _)| i)
}

/// Why these cuts cannot be made, if they cannot.
///
/// `ahead` is the index of the first segment that has not had its turn.
pub(crate) fn check_cuts(
    rundown: &Rundown,
    ahead: usize,
    cuts: &[Cut],
) -> Result<(), &'static str> {
    for (n, cut) in cuts.iter().enumerate() {
        if cuts[..n].iter().any(|c| c.id == cut.id) {
            return Err("an item can only be changed once");
        }
        let index = rundown.index_of(cut.id);
        let Some(index) = index.filter(|&i| i >= ahead) else {
            return Err("an item has already started, or is no longer in the rundown");
        };
        let seg = &rundown.segments[index];
        if seg.protected {
            return Err("a protected item cannot be cut");
        }
        if seg.dropped {
            return Err("an item is already dropped");
        }
        if cut.dropped {
            if seg.is_hard_anchor() {
                return Err("an item with a fixed start time cannot be dropped");
            }
        } else if cut.planned >= seg.planned || (cut.planned.as_millis() as i64) < SHORTEST_BY_HAND
        {
            return Err("an item can only get shorter, down to 1 minute");
        }
    }
    Ok(())
}

impl Situation<'_> {
    fn first_ahead(&self) -> usize {
        self.current.map_or(0, |c| c.index + 1)
    }

    fn slots(&self) -> Vec<Slot> {
        self.rundown.segments.iter().map(Slot::from).collect()
    }

    fn times(&self, slots: &[Slot]) -> Vec<Times> {
        project_slots(slots, self.current, self.now_ms, self.armed)
    }

    /// Every anchor still ahead and the end of the show, met or not.
    fn windows(&self, slots: &[Slot], times: &[Times]) -> Vec<Window> {
        let mut out = Vec::new();
        let mut from = self.first_ahead();
        for i in self.first_ahead()..slots.len() {
            if let Some(over_ms) = times[i].over_ms.filter(|_| !slots[i].dropped) {
                out.push(Window {
                    anchor: Some(i),
                    at_ms: slots[i].scheduled,
                    over_ms,
                    items: from..i,
                });
                from = i;
            }
        }
        let at_ms = times
            .last()
            .zip(slots.last())
            .and_then(|(t, s)| Some(t.planned_start? + s.original));
        let expected = times.iter().rev().find_map(|t| t.end);
        let over_ms = match at_ms {
            Some(planned) => expected.map(|end| end - planned),
            None => {
                let ahead = slots.get(self.first_ahead()..).unwrap_or_default();
                let won: i64 = ahead.iter().map(|s| s.original - s.length()).sum();
                Some(self.behind_ms - won)
            }
        };
        out.extend(over_ms.map(|over_ms| Window {
            anchor: None,
            at_ms,
            over_ms,
            items: from..slots.len(),
        }));
        out
    }

    fn missed(&self, slots: &[Slot], times: &[Times]) -> Vec<Window> {
        let mut windows = self.windows(slots, times);
        windows.retain(|w| w.over_ms >= TOLERANCE);
        windows
    }

    fn goal(&self, window: &Window) -> Goal {
        let anchor = window.anchor.map(|i| &self.rundown.segments[i]);
        Goal {
            anchor: anchor.map(|s| s.id),
            title: anchor.map(|s| s.title.clone()).unwrap_or_default(),
            at_ms: window.at_ms,
            over_ms: window.over_ms,
        }
    }

    /// The goals missed now, as they would stand after `cuts`.
    pub fn outcome(&self, cuts: &[Cut]) -> Vec<Goal> {
        let mut slots = self.slots();
        let missed = self.missed(&slots, &self.times(&slots));
        for cut in cuts {
            if let Some(i) = self.rundown.index_of(cut.id) {
                slots[i].planned = cut.planned.as_millis() as i64;
                slots[i].dropped = cut.dropped;
            }
        }
        let after = self.windows(&slots, &self.times(&slots));
        after
            .iter()
            .filter(|w| missed.iter().any(|m| m.anchor == w.anchor))
            .map(|w| self.goal(w))
            .collect()
    }

    /// The goals missed, what could be cut to meet them, and suggestions.
    pub fn suggest(&self) -> (Vec<Goal>, Vec<RecoveryItem>, Vec<RecoveryOption>) {
        let slots = self.slots();
        let times = self.times(&slots);
        let missed = self.missed(&slots, &times);

        let goals = missed.iter().map(|w| self.goal(w)).collect();
        let items = missed
            .iter()
            .flat_map(|w| w.items.clone())
            .map(|i| &self.rundown.segments[i])
            .filter(|s| !s.protected && !s.dropped)
            .map(RecoveryItem::from)
            .collect();

        let trim = |pick: Pick| -> Vec<Cut> {
            missed
                .iter()
                .flat_map(|w| self.trim(w, &slots, &times, pick))
                .collect()
        };
        // Offered only when it meets every goal.
        let drops: Option<Vec<Cut>> = missed.iter().map(|w| self.drop_one(w, &slots)).collect();

        let mut options: Vec<RecoveryOption> = Vec::new();
        for (kind, cuts) in [
            (OptionKind::TrimEvenly, trim(evenly)),
            (OptionKind::FewestChanges, trim(longest)),
            (OptionKind::DropOne, drops.unwrap_or_default()),
        ] {
            if !cuts.is_empty() && options.iter().all(|o| o.cuts != cuts) {
                let goals = self.outcome(&cuts);
                options.push(RecoveryOption { kind, cuts, goals });
            }
        }
        (goals, items, options)
    }

    /// Take minutes one by one from the item `pick` chooses, until the goal is
    /// met or nothing more helps.
    fn trim(&self, window: &Window, slots: &[Slot], times: &[Times], pick: Pick) -> Vec<Cut> {
        let segments = &self.rundown.segments;
        let mut trims: Vec<Trim> = window
            .items
            .clone()
            .filter(|&i| !segments[i].protected && !slots[i].dropped)
            .map(|index| Trim {
                index,
                length: slots[index].planned,
                max: (slots[index].planned - SHORTEST_SUGGESTED) / MINUTE,
                cut: 0,
            })
            .collect();
        // An item is never expected before its own scheduled start, so what
        // is cut before it helps only as far as it is running late.
        let late: Vec<Option<i64>> = window
            .items
            .clone()
            .map(|i| match (times[i].start, slots[i].scheduled) {
                (Some(start), Some(at)) if !slots[i].dropped && !slots[i].anchor => {
                    Some(start - at)
                }
                _ => None,
            })
            .collect();

        let mut won = 0;
        for _ in 0..MOST_MINUTES {
            let left = (window.over_ms - won + TOLERANCE) / MINUTE;
            if left <= 0 {
                break;
            }
            let mut useful = vec![i64::MAX; trims.len()];
            let mut cut_before: i64 = trims.iter().map(|t| t.cut * MINUTE).sum();
            let mut least = i64::MAX;
            let mut n = trims.len();
            for i in window.items.clone().rev() {
                if n > 0 && trims[n - 1].index == i {
                    n -= 1;
                    useful[n] = least;
                    cut_before -= trims[n].cut * MINUTE;
                }
                if let Some(late) = late[i - window.items.start] {
                    least = least.min(late - cut_before);
                }
            }
            let free: Vec<(usize, &Trim)> = trims
                .iter()
                .enumerate()
                .filter(|(t, trim)| trim.cut < trim.max && useful[*t] > 0)
                .collect();
            let Some(best) = pick(&free, left) else {
                break;
            };
            trims[best].cut += 1;
            won += useful[best].min(MINUTE);
        }
        trims
            .iter()
            .filter(|t| t.cut > 0)
            .map(|t| Cut {
                id: segments[t.index].id,
                planned: Duration::from_millis((t.length - t.cut * MINUTE) as u64),
                dropped: false,
            })
            .collect()
    }

    /// The shortest item that meets the goal by itself when dropped.
    fn drop_one(&self, window: &Window, slots: &[Slot]) -> Option<Cut> {
        let segments = &self.rundown.segments;
        let mut candidates: Vec<usize> = window
            .items
            .clone()
            .filter(|&i| !segments[i].protected && !slots[i].dropped && !slots[i].anchor)
            .collect();
        candidates.sort_by_key(|&i| (slots[i].planned, std::cmp::Reverse(i)));
        let mut slots = slots.to_vec();
        candidates.into_iter().find_map(|i| {
            slots[i].dropped = true;
            let after = self.windows(&slots, &self.times(&slots));
            slots[i].dropped = false;
            after
                .iter()
                .any(|w| w.anchor == window.anchor && w.over_ms < TOLERANCE)
                .then(|| Cut {
                    id: segments[i].id,
                    planned: segments[i].planned,
                    dropped: true,
                })
        })
    }
}
