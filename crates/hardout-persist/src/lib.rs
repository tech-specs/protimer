//! Disk I/O for HardOut: the `.hardout` project container, CSV rundown
//! import/export, and autosave/crash-recovery. The only crate that touches
//! the filesystem.

pub mod autosave;
pub mod container;
pub mod csv_io;

use std::collections::BTreeMap;

pub use autosave::{
    clear_recovery, load_recovery, save_autosave, save_runtime_checkpoint, ProjectIdentity,
    RecoveryData,
};
pub use container::{load_project, save_project, ProjectBundle};
pub use csv_io::{
    export_csv, import_csv, parse_duration_field, parse_rundown_text, ImportedRow, RundownImport,
};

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
