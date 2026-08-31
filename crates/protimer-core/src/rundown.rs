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

    /// Parse `H:MM` / `HH:MM` (24-hour). Returns `None` on anything else —
    /// callers decide whether that is an error or simply "no scheduled
    /// start", so this never guesses.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (h, m) = text.split_once(':')?;
        let h: u32 = h.trim().parse().ok()?;
        let m: u32 = m.trim().parse().ok()?;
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
            notes: String::new(),
            thresholds: None,
            scheduled_start: None,
            anchor: false,
        }
    }

    /// Builder-style scheduled start, for tests and CSV import.
    pub fn at(mut self, start: TimeOfDay) -> Self {
        self.scheduled_start = Some(start);
        self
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
        self.segments.iter().map(|s| s.planned).sum()
    }

    pub fn get(&self, index: usize) -> Option<&Segment> {
        self.segments.get(index)
    }
}
