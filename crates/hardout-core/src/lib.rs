//! HardOut core domain: rundown model, timer engine, layouts, wire types.
//!
//! This crate is pure: no I/O, no async, no platform dependencies. Time enters
//! only as `std::time::Instant` parameters, which makes every timing behavior
//! deterministic and unit-testable.

pub mod alerts;
pub mod command;
pub mod crew;
pub mod engine;
pub mod event;
pub mod layout;
pub mod ledger;
pub mod message;
pub mod preflight;
pub mod project;
pub mod recovery;
pub mod rundown;
pub mod snapshot;
pub mod timer;

pub use command::{Command, CommandSource};
pub use crew::{CrewItem, CrewStatus, CrewTimer, CrewView};
pub use engine::Engine;
pub use event::Event;
pub use layout::{ComponentInstance, ComponentKind, Layout, Rect, Style, Theme};
pub use ledger::{RunId, RunOutcome, SegmentRun};
pub use message::{DisplayMessage, MessagePreset};
pub use preflight::{document_checks, CheckStatus, PreflightCheck};
pub use project::{MonitorRef, OutputConfig, Project, ProjectMeta, SchedulePolicy, Settings};
pub use recovery::{
    Cut, Goal, OptionKind, RecoveryItem, RecoveryOption, RecoveryRequest, RecoveryView,
    RequestStatus,
};
pub use rundown::{Rundown, Segment, SegmentId, Thresholds, TimeOfDay};
pub use snapshot::{Phase, ShowMode, StateSnapshot};
pub use timer::{ShowClock, SpeakerTimer, TrtMode};

/// Serde helper: (de)serialize `std::time::Duration` as integer milliseconds.
/// All durations cross the wire and hit disk as plain `u64` ms.
pub mod ms {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(d.as_millis() as u64)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        Ok(Duration::from_millis(u64::deserialize(d)?))
    }
}

/// As [`ms`], for lengths that may be absent.
pub mod opt_ms {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
        d.map(|d| d.as_millis() as u64).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
        Ok(Option::<u64>::deserialize(d)?.map(Duration::from_millis))
    }
}
