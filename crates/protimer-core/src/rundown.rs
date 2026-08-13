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
        }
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

/// Actual elapsed time recorded for a segment the operator has advanced past.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentRecord {
    pub segment_id: SegmentId,
    #[serde(with = "crate::ms")]
    pub actual: Duration,
    #[serde(with = "crate::ms")]
    pub planned: Duration,
}
