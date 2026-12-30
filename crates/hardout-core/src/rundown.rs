use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SegmentId(pub Uuid);

impl SegmentId {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

/// Remaining-time boundaries at which a countdown changes color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thresholds {
    /// Remaining time at or below which the display turns amber.
    #[serde(with = "crate::ms")]
    pub amber_remaining: Duration,
    /// Remaining time at or below which the display turns red.
    #[serde(with = "crate::ms")]
    pub red_remaining: Duration,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            amber_remaining: Duration::from_secs(120),
            red_remaining: Duration::from_secs(60),
        }
    }
}

/// A wall-clock time of day, as minutes since local midnight.
///
/// Show rundowns are wall-clock documents ("09:15 Keynote"), so segments
/// can carry the time they are meant to start. Stored as minutes rather
/// than a date-time because a rundown is a plan for *a* show day, not a
/// specific instant: the app supplies today's date at runtime.
///
/// Values may exceed 24 h for shows running past midnight (`26:30` = 02:30
/// the next day), which keeps ordering monotonic across the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TimeOfDay(pub u32);

impl TimeOfDay {
    pub const fn from_minutes(minutes: u32) -> Self {
        Self(minutes)
    }

    /// Parse `H:MM`, `HH:MM` or the colon-less `HHMM` form show documents
    /// often use (`0915`). Minutes are always two digits, so `9:1` is
    /// rejected rather than guessed at. Returns `None` on anything else —
    /// callers decide whether that is an error or simply "no scheduled
    /// start", so this never guesses.
    ///
    /// This mirrors `parseTimeOfDay` in `ui/src/lib/format.ts`; the two must
    /// agree or a rundown means one thing in the editor and another in the
    /// engine.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (h, m) = match text.split_once(':') {
            Some((h, m)) => (h, m),
            // Colon-less: the last two bytes are the minutes. `get` rather
            // than `split_at` — a multi-byte character straddling the cut
            // would panic, and this parses arbitrary CSV cells.
            None => {
                let cut = text.len().checked_sub(2)?;
                (text.get(..cut)?, text.get(cut..)?)
            }
        };
        // Deliberately NOT trimmed: only the whole string is. "9 :15" and
        // "9 15" are rejected here exactly as parseTimeOfDay rejects them,
        // so a cell never means one thing in Rust and another in the editor.
        if m.len() != 2 || !m.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let h: u32 = h.parse().ok()?;
        let m: u32 = m.parse().ok()?;
        if m > 59 || h > 47 {
            return None;
        }
        Some(Self(h * 60 + m))
    }

    pub fn minutes(self) -> u32 {
        self.0
    }

    /// Milliseconds since local midnight — the unit the snapshot speaks.
    pub fn as_ms(self) -> i64 {
        self.0 as i64 * 60_000
    }

    /// `HH:MM`, wrapping past-midnight values back into a 24-hour clock so
    /// `26:30` displays as `02:30`.
    pub fn format(self) -> String {
        format!("{:02}:{:02}", (self.0 / 60) % 24, self.0 % 60)
    }

    /// `HH:MM` on the show day, without wrapping: `26:30` stays `26:30`.
    /// The lossless counterpart of [`TimeOfDay::parse`] — use this wherever
    /// the text will be read back (CSV export, edit fields), because the
    /// wrapped form of a past-midnight start parses as a day earlier.
    pub fn format_show_day(self) -> String {
        format!("{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub id: SegmentId,
    pub title: String,
    #[serde(default)]
    pub presenter: String,
    /// Allotted (planned) duration.
    #[serde(with = "crate::ms")]
    pub planned: Duration,
    /// The length the plan was made with, once the segment has been cut to
    /// get back on time. See [`Segment::baseline`].
    #[serde(default, with = "crate::opt_ms")]
    pub original_planned: Option<Duration>,
    /// Cut from the show to get back on time: Next and Prev pass over it.
    /// Jumping to it brings it back.
    #[serde(default)]
    pub dropped: bool,
    /// Never cut to get back on time.
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub notes: String,
    /// Per-segment override; `None` uses the show default thresholds.
    #[serde(default)]
    pub thresholds: Option<Thresholds>,
    /// Wall-clock time this segment is scheduled to start. `None` means the
    /// segment simply follows the previous one — the duration-only rundowns
    /// that worked before this field existed still behave identically.
    #[serde(default)]
    pub scheduled_start: Option<TimeOfDay>,
    /// A hard anchor: this segment starts at its scheduled time regardless
    /// of what ran long before it (satellite windows, meal service, union
    /// breaks, broadcast hits). Entering one puts the show back on schedule
    /// by definition. Meaningless without `scheduled_start`.
    #[serde(default)]
    pub anchor: bool,
}

impl Segment {
    pub fn new(title: impl Into<String>, planned: Duration) -> Self {
        Self {
            id: SegmentId::new(),
            title: title.into(),
            presenter: String::new(),
            planned,
            original_planned: None,
            dropped: false,
            protected: false,
            notes: String::new(),
            thresholds: None,
            scheduled_start: None,
            anchor: false,
        }
    }

    /// The length the plan was made with. "How late are we" is measured
    /// against this: measured against a cut length, the plan would shrink with
    /// every cut and the show would look as late as before.
    pub fn baseline(&self) -> Duration {
        self.original_planned.unwrap_or(self.planned)
    }

    /// Change the length but remember what the plan was made with.
    pub fn cut_to(&mut self, planned: Duration) {
        let baseline = self.baseline();
        self.planned = planned;
        self.original_planned = (planned != baseline).then_some(baseline);
    }

    /// Builder-style scheduled start, for tests and CSV import.
    pub fn at(mut self, start: TimeOfDay) -> Self {
        self.scheduled_start = Some(start);
        self
    }

    /// True for an anchor that can actually hold: one with a time to start
    /// at. Entry paths refuse an anchor without one, but a hand-edited or
    /// externally produced project file can still carry it.
    pub fn is_hard_anchor(&self) -> bool {
        self.anchor && self.scheduled_start.is_some()
    }

    /// Whether getting back on time may shorten or drop this segment, once
    /// that it is still ahead is settled.
    pub fn can_cut(&self) -> bool {
        !self.protected && !self.dropped
    }

    /// Mark this segment a hard anchor (see [`Segment::anchor`]).
    pub fn anchored(mut self) -> Self {
        self.anchor = true;
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rundown {
    pub segments: Vec<Segment>,
}

impl Rundown {
    pub fn index_of(&self, id: SegmentId) -> Option<usize> {
        self.segments.iter().position(|s| s.id == id)
    }

    pub fn total_planned(&self) -> Duration {
        self.segments
            .iter()
            .filter(|s| !s.dropped)
            .map(|s| s.planned)
            .sum()
    }

    /// The segment Next leads to from `index` (`None`: before the first).
    pub fn next_index(&self, index: Option<usize>) -> Option<usize> {
        let from = index.map_or(0, |i| i + 1);
        (from..self.segments.len()).find(|&i| !self.segments[i].dropped)
    }

    pub fn prev_index(&self, index: usize) -> Option<usize> {
        self.segments[..index].iter().rposition(|s| !s.dropped)
    }

    pub fn get(&self, index: usize) -> Option<&Segment> {
        self.segments.get(index)
    }
}
