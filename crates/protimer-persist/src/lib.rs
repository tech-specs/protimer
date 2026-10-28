//! Disk I/O for ProTimer: the `.ptshow` project container, CSV rundown
//! import/export, and autosave/crash-recovery. The only crate that touches
//! the filesystem.

pub mod autosave;
pub mod container;
pub mod csv_io;
pub mod diff;
pub mod guard;
pub mod ics_io;
pub mod show_log;

use std::collections::BTreeMap;

pub use autosave::{
    clear_recovery, load_recovery, save_autosave, save_runtime_checkpoint, ProjectIdentity,
    RecoveryData,
};
pub use container::{load_project, save_project, ProjectBundle};
pub use csv_io::{export_csv, import_csv, parse_duration_field};
pub use diff::{diff_rundowns, DiffEntry};
pub use ics_io::{import_ics, parse_ics};
pub use show_log::{export_show_log, show_log_rows, ShowLogRow};

/// Binary assets (logos) keyed by asset id (their container filename).
pub type Assets = BTreeMap<String, Vec<u8>>;

#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("csv: {0}")]
    Csv(#[from] csv::Error),
    #[error("{0}")]
    Invalid(String),
}
