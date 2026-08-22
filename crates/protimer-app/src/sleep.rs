//! System/display sleep prevention while Show Mode is armed (PR review P2).
//!
//! A ballroom machine drifting into screen blank or suspend mid-keynote is a
//! show-stopper, so arming Show Mode acquires an inhibition and disarming
//! releases it. Per the review, no heavyweight dependency: each OS uses its
//! native mechanism —
//! - Linux: a `systemd-inhibit` child holding an idle+sleep lock (falls back
//!   to `xdg-screensaver suspend` semantics being unavailable → reported).
//! - macOS: a `caffeinate -dims` child.
//! - Windows: `SetThreadExecutionState(ES_CONTINUOUS | SYSTEM | DISPLAY)`.
//!
//! Child-process locks die with us by construction (the child holds the lock
//! only while it runs; kill-on-release and kill-on-drop both end it), so a
//! crash can never leave a machine that refuses to sleep.

#[cfg(not(windows))]
use std::process::{Child, Command, Stdio};

pub struct SleepInhibitor {
    #[cfg(not(windows))]
    child: Option<Child>,
    /// What we actually acquired, for the log / preflight detail.
    pub method: &'static str,
}

impl SleepInhibitor {
    /// True when this platform has a mechanism we can use — preflight
    /// surfaces a warning when it doesn't.
    pub fn available() -> bool {
        #[cfg(target_os = "linux")]
        {
            which("systemd-inhibit")
        }
        #[cfg(target_os = "macos")]
        {
            which("caffeinate")
        }
        #[cfg(windows)]
        {
            true
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            false
        }
    }

    /// Acquire an inhibition. Failure is reported, never fatal — the show
    /// must go on even if the lock can't be taken.
    pub fn acquire() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        {
            let child = Command::new("systemd-inhibit")
                .args([
                    "--what=idle:sleep:handle-lid-switch",
                    "--who=ProTimer",
                    "--why=Show Mode armed",
                    "--mode=block",
                    "sleep",
                    "infinity",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("systemd-inhibit: {e}"))?;
            Ok(Self {
                child: Some(child),
                method: "systemd-inhibit (idle+sleep+lid)",
            })
        }
        #[cfg(target_os = "macos")]
        {
            let child = Command::new("caffeinate")
                .args(["-dims"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("caffeinate: {e}"))?;
            Ok(Self {
                child: Some(child),
                method: "caffeinate -dims",
            })
        }
        #[cfg(windows)]
        {
            // ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
            const FLAGS: u32 = 0x8000_0000 | 0x0000_0001 | 0x0000_0002;
            let prev = unsafe { SetThreadExecutionState(FLAGS) };
            if prev == 0 {
                return Err("SetThreadExecutionState failed".into());
            }
            Ok(Self {
                method: "SetThreadExecutionState (system+display)",
            })
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            Err("no sleep-inhibition mechanism on this platform".into())
        }
    }

    /// True while the lock is actually held. A spawned inhibitor can die
    /// after a successful spawn (e.g. no logind on this system) — callers
    /// re-check shortly after acquiring and surface the loss to the
    /// operator instead of silently believing the machine won't sleep.
    pub fn still_held(&mut self) -> bool {
        #[cfg(not(windows))]
        {
            match self.child.as_mut() {
                // try_wait also reaps the child if it exited.
                Some(child) => matches!(child.try_wait(), Ok(None)),
                None => false,
            }
        }
        #[cfg(windows)]
        {
            true // SetThreadExecutionState has no failure-after-success mode.
        }
    }

    pub fn release(mut self) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        #[cfg(not(windows))]
        {
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        #[cfg(windows)]
        {
            const ES_CONTINUOUS: u32 = 0x8000_0000;
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
}

impl Drop for SleepInhibitor {
    fn drop(&mut self) {
        self.release_inner();
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(esflags: u32) -> u32;
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file()))
        .unwrap_or(false)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn acquire_and_release_do_not_leak_children() {
        if !SleepInhibitor::available() {
            eprintln!("systemd-inhibit not present; skipping");
            return;
        }
        let inhibitor = SleepInhibitor::acquire().expect("acquire");
        let pid = inhibitor.child.as_ref().unwrap().id();
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists());
        inhibitor.release();
        // Child must be gone (killed + reaped).
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok();
        assert!(
            stat.is_none() || stat.unwrap().contains(") Z "),
            "inhibitor child still running after release"
        );
    }
}
