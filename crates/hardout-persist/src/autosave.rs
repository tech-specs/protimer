//! Autosave + crash recovery. A show machine can lose power mid-show; on
//! restart the operator is offered the exact cue position, actuals, and
//! clock accumulations, optionally including the downtime.
//!
//! ## Generation consistency
//!
//! The runtime checkpoint is durably bound to the exact project bytes it was
//! taken against (length + CRC32 of the `.hardout` file). Recovery never
//! silently pairs a newer project with an older runtime: it restores the
//! newest *consistent* pair, walking the rolling copies if the tip was torn
//! by a crash between the two writes. If no consistent pair exists, the
//! newest loadable project is offered WITHOUT runtime state rather than
//! restoring clocks against the wrong document.

use crate::container::{load_project, save_project, ProjectBundle};
use crate::PersistError;
use hardout_core::engine::RuntimeState;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

const CURRENT: &str = "current.hardout";
const RUNTIME: &str = "runtime.json";
const ROLLING: usize = 5;
/// Autosave file extensions to recover from: ours, then the one used by the
/// development builds from before the rename. The format is the same.
const EXTENSIONS: [&str; 2] = ["hardout", "ptshow"];

#[derive(Debug)]
pub struct RecoveryData {
    pub bundle: ProjectBundle,
    /// `None` when no runtime checkpoint consistent with a loadable project
    /// exists — the project can be restored, but clocks/cue cannot.
    pub runtime: Option<RuntimeState>,
    /// The folder this was found in, to clear once the operator has answered.
    pub dir: PathBuf,
}

/// Content identity of a durably-written project autosave. Runtime
/// checkpoints are stamped with this so recovery only pairs a runtime with
/// the exact document it was taken against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectIdentity {
    pub len: u64,
    pub crc32: u32,
}

/// What `runtime.json` actually contains: the engine state plus the content
/// identity of the project autosave it belongs to.
#[derive(Debug, Serialize, Deserialize)]
struct RuntimeCheckpoint {
    #[serde(flatten)]
    runtime: RuntimeState,
    project_len: u64,
    project_crc32: u32,
}

fn rolling_path(dir: &Path, n: usize) -> PathBuf {
    dir.join(format!("current-{n}.hardout"))
}

fn content_identity(path: &Path) -> Option<ProjectIdentity> {
    let bytes = std::fs::read(path).ok()?;
    Some(ProjectIdentity {
        len: bytes.len() as u64,
        crc32: crc32(&bytes),
    })
}

/// Small, dependency-free CRC32 (IEEE). Content *identity*, not security.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Write a FULL autosave: rotate the rolling copies, write the project
/// container, then the runtime checkpoint stamped with the project's
/// content identity. Returns that identity so subsequent runtime-only
/// checkpoints ([`save_runtime_checkpoint`]) can be stamped without
/// re-reading or re-writing the document. Called from a blocking task,
/// debounced by the app.
pub fn save_autosave(
    dir: &Path,
    bundle: &ProjectBundle,
    runtime: &RuntimeState,
) -> Result<ProjectIdentity, PersistError> {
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

    let identity = content_identity(&current)
        .ok_or_else(|| PersistError::Invalid("autosave vanished before checkpoint".into()))?;
    write_checkpoint(dir, runtime, identity)?;
    Ok(identity)
}

/// Write ONLY the runtime checkpoint, stamped with the identity of the last
/// durably-written project autosave. This is the cheap path for live show
/// mutations (Start/Pause/Next/adjust/messages): no project clone, no asset
/// re-zip — one small atomic JSON write. The caller guarantees `identity`
/// came from a successful [`save_autosave`] for the SAME in-memory document;
/// if the document has changed since, a full save must be used instead.
/// Recovery keeps its guarantee either way: a stamp matching no on-disk
/// project degrades to project-only restore, never a mismatched pair.
pub fn save_runtime_checkpoint(
    dir: &Path,
    runtime: &RuntimeState,
    identity: ProjectIdentity,
) -> Result<(), PersistError> {
    std::fs::create_dir_all(dir)?;
    write_checkpoint(dir, runtime, identity)
}

fn write_checkpoint(
    dir: &Path,
    runtime: &RuntimeState,
    identity: ProjectIdentity,
) -> Result<(), PersistError> {
    let checkpoint = RuntimeCheckpoint {
        runtime: runtime.clone(),
        project_len: identity.len,
        project_crc32: identity.crc32,
    };
    let tmp = dir.join(format!("{RUNTIME}.tmp"));
    // Synced before the rename, like the project container: otherwise a power
    // cut can leave the new name pointing at an empty file, and an unreadable
    // checkpoint means no recovery is offered at all.
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(serde_json::to_string_pretty(&checkpoint)?.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, dir.join(RUNTIME))?;
    Ok(())
}

/// Present iff the app did not exit cleanly (clean exit calls
/// `clear_recovery`). Returns the newest consistent (project, runtime) pair,
/// falling back to project-only recovery when no pair matches. Corrupt data
/// never blocks startup.
pub fn load_recovery(dir: &Path) -> Option<RecoveryData> {
    let checkpoint: Option<RuntimeCheckpoint> = std::fs::read_to_string(dir.join(RUNTIME))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    // No checkpoint at all => nothing was mid-flight; don't offer recovery.
    let checkpoint = checkpoint?;

    let candidates: Vec<PathBuf> = EXTENSIONS
        .iter()
        .flat_map(|ext| {
            std::iter::once(dir.join(CURRENT))
                .chain((1..ROLLING).map(|n| rolling_path(dir, n)))
                .map(move |path| path.with_extension(ext))
        })
        .collect();

    // Newest project whose bytes match the checkpoint's identity.
    for path in &candidates {
        if content_identity(path)
            == Some(ProjectIdentity {
                len: checkpoint.project_len,
                crc32: checkpoint.project_crc32,
            })
        {
            if let Ok(bundle) = load_project(path) {
                return Some(RecoveryData {
                    bundle,
                    runtime: Some(checkpoint.runtime),
                    dir: dir.to_path_buf(),
                });
            }
        }
    }

    // No consistent pair: never marry this runtime to a different project.
    // Offer the newest loadable project alone.
    for path in &candidates {
        if let Ok(bundle) = load_project(path) {
            return Some(RecoveryData {
                bundle,
                runtime: None,
                dir: dir.to_path_buf(),
            });
        }
    }
    None
}

/// Called on clean shutdown and after the operator accepts/declines recovery.
pub fn clear_recovery(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RUNTIME));
}

#[cfg(test)]
mod tests {
    use super::*;
    use hardout_core::Segment;
    use std::time::Duration;

    fn bundle(name: &str) -> ProjectBundle {
        let mut b = ProjectBundle::default();
        b.project.meta.name = name.into();
        b.project
            .rundown
            .segments
            .push(Segment::new("Only", Duration::from_secs(60)));
        b
    }

    fn runtime(generation: u64) -> RuntimeState {
        RuntimeState {
            current_index: Some(0),
            current_segment_id: None,
            runs: vec![],
            anchor_baseline: Some(0),
            uncut: vec![],
            timer_accumulated_ms: 30_000,
            timer_adjustment_ms: 0,
            timer_was_running: true,
            trt_accumulated_ms: 90_000,
            trt_was_running: true,
            wall_ms: 1_000,
            generation,
        }
    }

    /// Rewrite an autosave folder as the builds from before the rename left it.
    fn as_before_the_rename(dir: &Path) {
        for path in
            std::iter::once(dir.join(CURRENT)).chain((1..ROLLING).map(|n| rolling_path(dir, n)))
        {
            if path.exists() {
                std::fs::rename(&path, path.with_extension("ptshow")).unwrap();
            }
        }
        let raw = std::fs::read_to_string(dir.join(RUNTIME)).unwrap();
        let mut checkpoint: serde_json::Value = serde_json::from_str(&raw).unwrap();
        checkpoint
            .as_object_mut()
            .unwrap()
            .remove("anchor_baseline");
        std::fs::write(dir.join(RUNTIME), checkpoint.to_string()).unwrap();
    }

    #[test]
    fn a_crash_from_before_the_rename_is_recovered() {
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("Older"), &runtime(1)).unwrap();
        save_autosave(dir.path(), &bundle("Newest"), &runtime(2)).unwrap();
        as_before_the_rename(dir.path());

        let rec = load_recovery(dir.path()).expect("recovery data present");
        assert_eq!(rec.bundle.project.meta.name, "Newest");
        assert_eq!(rec.runtime.unwrap().timer_accumulated_ms, 30_000);

        clear_recovery(&rec.dir);
        assert!(load_recovery(dir.path()).is_none(), "offered only once");
        assert!(
            dir.path().join("current.ptshow").exists(),
            "kept as a backup"
        );
    }

    #[test]
    fn crash_recovery_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("Recover Me"), &runtime(1)).unwrap();

        let rec = load_recovery(dir.path()).expect("recovery data present");
        assert_eq!(rec.bundle.project.meta.name, "Recover Me");
        let rt = rec.runtime.expect("consistent pair restores runtime");
        assert_eq!(rt.timer_accumulated_ms, 30_000);
        assert!(rt.timer_was_running);

        clear_recovery(dir.path());
        assert!(load_recovery(dir.path()).is_none());
    }

    #[test]
    fn rolling_copies_rotate() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..8 {
            save_autosave(dir.path(), &bundle(&format!("v{i}")), &runtime(i)).unwrap();
        }
        assert!(dir.path().join(CURRENT).exists());
        for n in 1..ROLLING {
            assert!(rolling_path(dir.path(), n).exists(), "current-{n} missing");
        }
        assert!(!rolling_path(dir.path(), ROLLING).exists());
    }

    #[test]
    fn corrupt_runtime_treated_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("X"), &runtime(1)).unwrap();
        std::fs::write(dir.path().join(RUNTIME), "{ not json").unwrap();
        assert!(load_recovery(dir.path()).is_none());
    }

    #[test]
    fn stale_runtime_pairs_with_matching_rolled_project_not_newer_one() {
        // Simulates a crash after the project write but before the runtime
        // write: runtime.json still describes generation 1 while
        // current.hardout is generation 2. Recovery must restore the OLD
        // project (rolled to current-1) with its matching runtime — never
        // the newer project with the older runtime.
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("gen1"), &runtime(1)).unwrap();
        let gen1_checkpoint = std::fs::read(dir.path().join(RUNTIME)).unwrap();
        save_autosave(dir.path(), &bundle("gen2"), &runtime(2)).unwrap();
        // "Crash" left the old checkpoint on disk.
        std::fs::write(dir.path().join(RUNTIME), gen1_checkpoint).unwrap();

        let rec = load_recovery(dir.path()).unwrap();
        assert_eq!(rec.bundle.project.meta.name, "gen1");
        assert_eq!(rec.runtime.unwrap().generation, 1);
    }

    #[test]
    fn torn_project_falls_back_to_project_only() {
        // The checkpoint references project bytes that no longer exist
        // anywhere (tip corrupted, no rolling match): the runtime must be
        // dropped rather than applied to a different document.
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("old"), &runtime(1)).unwrap();
        save_autosave(dir.path(), &bundle("tip"), &runtime(2)).unwrap();
        // Tear the tip (truncate): identity mismatch AND unloadable.
        let current = dir.path().join(CURRENT);
        let bytes = std::fs::read(&current).unwrap();
        std::fs::write(&current, &bytes[..bytes.len() / 2]).unwrap();

        let rec = load_recovery(dir.path()).unwrap();
        assert!(
            rec.runtime.is_none(),
            "runtime must not attach to a non-matching project"
        );
        assert_eq!(rec.bundle.project.meta.name, "old");
    }

    #[test]
    fn runtime_only_checkpoint_pairs_with_existing_project() {
        // The cheap path: full save once, then only runtime checkpoints as
        // the show progresses. Recovery must restore the project with the
        // NEWEST runtime, and the project container must not be rewritten.
        let dir = tempfile::tempdir().unwrap();
        let identity = save_autosave(dir.path(), &bundle("Live Show"), &runtime(1)).unwrap();
        let project_bytes = std::fs::read(dir.path().join(CURRENT)).unwrap();

        save_runtime_checkpoint(dir.path(), &runtime(2), identity).unwrap();
        save_runtime_checkpoint(dir.path(), &runtime(3), identity).unwrap();

        assert_eq!(
            std::fs::read(dir.path().join(CURRENT)).unwrap(),
            project_bytes,
            "runtime checkpoint must not touch the project container"
        );
        let rec = load_recovery(dir.path()).unwrap();
        assert_eq!(rec.bundle.project.meta.name, "Live Show");
        assert_eq!(rec.runtime.unwrap().generation, 3);
    }

    #[test]
    fn runtime_checkpoint_with_stale_identity_degrades_to_project_only() {
        // A checkpoint stamped against project bytes that no longer exist
        // anywhere (e.g. the autosave dir was externally replaced) must
        // never marry its runtime to the different document on disk.
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("Real"), &runtime(1)).unwrap();
        save_runtime_checkpoint(
            dir.path(),
            &runtime(9),
            ProjectIdentity {
                len: 12_345,
                crc32: 0xDEAD_BEEF,
            },
        )
        .unwrap();

        let rec = load_recovery(dir.path()).unwrap();
        assert_eq!(rec.bundle.project.meta.name, "Real");
        assert!(
            rec.runtime.is_none(),
            "mismatched identity must drop the runtime, not misattach it"
        );
    }

    #[test]
    fn missing_checkpoint_offers_nothing() {
        // A project autosave with no runtime checkpoint means the last exit
        // was clean; startup must not nag the operator.
        let dir = tempfile::tempdir().unwrap();
        save_autosave(dir.path(), &bundle("X"), &runtime(1)).unwrap();
        clear_recovery(dir.path());
        assert!(load_recovery(dir.path()).is_none());
    }
}
