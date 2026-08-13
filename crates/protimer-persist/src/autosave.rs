//! Autosave + crash recovery. A show machine can lose power mid-show; on
//! restart the operator is offered the exact cue position, actuals, and
//! clock accumulations, optionally including the downtime.

use crate::container::{load_project, save_project, ProjectBundle};
use crate::PersistError;
use protimer_core::engine::RuntimeState;
use std::path::{Path, PathBuf};

const CURRENT: &str = "current.ptshow";
const RUNTIME: &str = "runtime.json";
const ROLLING: usize = 5;

#[derive(Debug)]
pub struct RecoveryData {
    pub bundle: ProjectBundle,
    pub runtime: RuntimeState,
}

fn rolling_path(dir: &Path, n: usize) -> PathBuf {
    dir.join(format!("current-{n}.ptshow"))
}

/// Write an autosave: rotate the rolling copies, then write the project
/// container and the runtime position. Called from a blocking task, debounced
/// by the app layer.
pub fn save_autosave(
    dir: &Path,
    bundle: &ProjectBundle,
    runtime: &RuntimeState,
) -> Result<(), PersistError> {
    std::fs::create_dir_all(dir)?;
    let current = dir.join(CURRENT);
    if current.exists() {
        // Rotate: current-4 dropped, current -> current-1 -> ... -> current-4
        let _ = std::fs::remove_file(rolling_path(dir, ROLLING - 1));
        for n in (1..ROLLING - 1).rev() {
            let _ = std::fs::rename(rolling_path(dir, n), rolling_path(dir, n + 1));
        }
        let _ = std::fs::rename(&current, rolling_path(dir, 1));
    }
    save_project(&current, bundle)?;

    let tmp = dir.join(format!("{RUNTIME}.tmp"));
    std::fs::write(&tmp, serde_json::to_string_pretty(runtime)?)?;
    std::fs::rename(&tmp, dir.join(RUNTIME))?;
    Ok(())
}

/// Present iff the app did not exit cleanly (clean exit calls
/// `clear_recovery`). Corrupt recovery data is treated as absent — a bad
/// autosave must never block startup.
pub fn load_recovery(dir: &Path) -> Option<RecoveryData> {
    let runtime_raw = std::fs::read_to_string(dir.join(RUNTIME)).ok()?;
    let runtime: RuntimeState = serde_json::from_str(&runtime_raw).ok()?;
    let bundle = load_project(&dir.join(CURRENT)).ok()?;
    Some(RecoveryData { bundle, runtime })
}

/// Called on clean shutdown and after the operator accepts/declines recovery.
pub fn clear_recovery(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RUNTIME));
}

#[cfg(test)]
mod tests {
    use super::*;
    use protimer_core::Segment;
    use std::time::Duration;

    fn bundle() -> ProjectBundle {
        let mut b = ProjectBundle::default();
        b.project.meta.name = "Recover Me".into();
        b.project
            .rundown
            .segments
            .push(Segment::new("Only", Duration::from_secs(60)));
        b
    }

    fn runtime() -> RuntimeState {
        RuntimeState {
            current_index: Some(0),
            records: vec![],
            timer_accumulated_ms: 30_000,
            timer_adjustment_ms: 0,
            timer_was_running: true,
            trt_accumulated_ms: 90_000,
            trt_was_running: true,
            wall_ms: 1_000,
        }
    }

    #[test]
    fn crash_recovery_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle(), &runtime()).unwrap();

        // "Crash": no clean exit. Recovery is offered.
        let rec = load_recovery(dir.path()).expect("recovery data present");
        assert_eq!(rec.bundle.project.meta.name, "Recover Me");
        assert_eq!(rec.runtime.timer_accumulated_ms, 30_000);
        assert!(rec.runtime.timer_was_running);

        // Clean exit clears it.
        clear_recovery(dir.path());
        assert!(load_recovery(dir.path()).is_none());
    }

    #[test]
    fn rolling_copies_rotate() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..8 {
            save_autosave(dir.path(), &bundle(), &runtime()).unwrap();
        }
        assert!(dir.path().join("current.ptshow").exists());
        for n in 1..ROLLING {
            assert!(rolling_path(dir.path(), n).exists(), "current-{n} missing");
        }
        assert!(!rolling_path(dir.path(), ROLLING).exists());
    }

    #[test]
    fn corrupt_runtime_treated_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle(), &runtime()).unwrap();
        std::fs::write(dir.path().join(RUNTIME), "{ not json").unwrap();
        assert!(load_recovery(dir.path()).is_none());
    }
}
