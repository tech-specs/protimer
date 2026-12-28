//! The versioned PUBLIC control surface for LAN clients (HTTP/WS/OSC).
//!
//! Remote input is never deserialized into the full internal
//! [`protimer_core::Command`] enum: internal document/configuration
//! operations (project load, rundown mutation, layout/output/theme changes)
//! must not become remotely reachable simply because they exist internally.
//! `RemoteCommandV1` is the explicit allowlist of live-control operations,
//! with bounds validated at the trust boundary; only after validation is it
//! translated into an internal command.

use protimer_core::{Command, SegmentId};
use serde::{Deserialize, Serialize};

/// Bounds enforced at the boundary. Generous for live use, hostile to abuse.
pub const MAX_MESSAGE_CHARS: usize = 200;
pub const MAX_ADJUST_MS: i64 = 60 * 60 * 1000; // +/- 1 hour per command
pub const MAX_AUTO_CLEAR_MS: u64 = 60 * 60 * 1000;
pub const MAX_JUMP_INDEX: usize = 10_000;
pub const MAX_PRESET_N: u32 = 9;

/// Allowlisted live-control operations, wire-compatible (same serde tags)
/// with the corresponding internal commands so existing OSC/HTTP button
/// mappings keep working.
// NOTE: serde ignores `deny_unknown_fields` on internally-tagged enums, so
// unrecognized EXTRA fields are ignored; authority comes solely from the
// `type` tag, and unknown tags are rejected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteCommandV1 {
    StartTimer,
    PauseTimer,
    ToggleTimer,
    ResetTimer,
    AdjustTimer {
        delta_ms: i64,
    },
    NextCue,
    PrevCue,
    JumpToCue {
        id: SegmentId,
    },
    JumpToIndex {
        index: usize,
    },
    StartTrt,
    PauseTrt,
    ResetTrt,
    PauseAll,
    SetMessage {
        text: String,
        #[serde(default)]
        flash: bool,
        #[serde(default)]
        auto_clear_ms: Option<u64>,
    },
    MessagePreset {
        n: u32,
    },
    ClearMessage,
    Blackout {
        on: bool,
    },
    FlashDisplays,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RemoteError {
    #[error("adjustment out of range (max +/-{MAX_ADJUST_MS} ms)")]
    AdjustOutOfRange,
    #[error("message too long (max {MAX_MESSAGE_CHARS} chars)")]
    MessageTooLong,
    #[error("auto_clear out of range (max {MAX_AUTO_CLEAR_MS} ms)")]
    AutoClearOutOfRange,
    #[error("index out of range")]
    IndexOutOfRange,
}

impl RemoteCommandV1 {
    /// Validate bounds, then translate into the internal command. This is the
    /// ONLY path from network input to the engine funnel.
    pub fn into_command(self) -> Result<Command, RemoteError> {
        use RemoteCommandV1 as R;
        Ok(match self {
            R::StartTimer => Command::StartTimer,
            R::PauseTimer => Command::PauseTimer,
            R::ToggleTimer => Command::ToggleTimer,
            R::ResetTimer => Command::ResetTimer { confirm: false },
            R::AdjustTimer { delta_ms } => {
                // Not `abs()`: i64::MIN has none, and in release it wraps
                // back to a negative number that passes the check.
                if !(-MAX_ADJUST_MS..=MAX_ADJUST_MS).contains(&delta_ms) {
                    return Err(RemoteError::AdjustOutOfRange);
                }
                Command::AdjustTimer { delta_ms }
            }
            R::NextCue => Command::NextCue,
            R::PrevCue => Command::PrevCue,
            R::JumpToCue { id } => Command::JumpToCue { id },
            R::JumpToIndex { index } => {
                if index > MAX_JUMP_INDEX {
                    return Err(RemoteError::IndexOutOfRange);
                }
                Command::JumpToIndex { index }
            }
            R::StartTrt => Command::StartTrt,
            R::PauseTrt => Command::PauseTrt,
            R::ResetTrt => Command::ResetTrt { confirm: false },
            R::PauseAll => Command::PauseAll,
            R::SetMessage {
                text,
                flash,
                auto_clear_ms,
            } => {
                if text.chars().count() > MAX_MESSAGE_CHARS {
                    return Err(RemoteError::MessageTooLong);
                }
                if auto_clear_ms.is_some_and(|ms| ms > MAX_AUTO_CLEAR_MS) {
                    return Err(RemoteError::AutoClearOutOfRange);
                }
                Command::SetMessage {
                    text,
                    flash,
                    auto_clear_ms,
                }
            }
            R::MessagePreset { n } => {
                if n == 0 || n > MAX_PRESET_N {
                    return Err(RemoteError::IndexOutOfRange);
                }
                Command::MessagePreset { n }
            }
            R::ClearMessage => Command::ClearMessage,
            R::Blackout { on } => Command::Blackout { on },
            R::FlashDisplays => Command::FlashDisplays,
        })
    }
}

/// Parse + validate + translate one remote JSON payload. Unknown or
/// non-allowlisted `type` tags fail parsing.
pub fn parse_remote_json(body: &str) -> Result<Command, String> {
    parse_remote_json_with_id(body).map(|(_, cmd)| cmd)
}

/// Like [`parse_remote_json`], also extracting an optional client `id`
/// (max 128 chars). Extra fields including `id` do not grant authority —
/// only the `type` tag selects the allowlisted operation.
pub fn parse_remote_json_with_id(body: &str) -> Result<(Option<String>, Command), String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("not an allowed remote command: {e}"))?;
    let id = value
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty() && s.len() <= 128);
    let remote: RemoteCommandV1 =
        serde_json::from_value(value).map_err(|e| format!("not an allowed remote command: {e}"))?;
    let cmd = remote.into_command().map_err(|e| e.to_string())?;
    Ok((id, cmd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlisted_commands_translate() {
        assert_eq!(
            parse_remote_json(r#"{"type":"start_timer"}"#).unwrap(),
            Command::StartTimer
        );
        assert_eq!(
            parse_remote_json(r#"{"type":"adjust_timer","delta_ms":-60000}"#).unwrap(),
            Command::AdjustTimer { delta_ms: -60000 }
        );
        assert_eq!(
            parse_remote_json(r#"{"type":"set_message","text":"WRAP UP","flash":true}"#).unwrap(),
            Command::SetMessage {
                text: "WRAP UP".into(),
                flash: true,
                auto_clear_ms: None
            }
        );
    }

    #[test]
    fn internal_operations_are_not_remotely_reachable() {
        // Document/config operations exist internally but must be rejected
        // at the remote boundary.
        for payload in [
            r#"{"type":"load_project","project":{}}"#,
            r#"{"type":"set_rundown","rundown":{"segments":[]}}"#,
            r#"{"type":"remove_segment","id":"00000000-0000-0000-0000-000000000000"}"#,
            r#"{"type":"set_theme","theme":{"colors":{},"fonts":{}}}"#,
            r#"{"type":"set_outputs","outputs":[]}"#,
            r#"{"type":"assign_layout","window":"display-1","layout_id":"x"}"#,
            r#"{"type":"upsert_layout","layout":{"id":"x","name":"x","components":[]}}"#,
            r#"{"type":"set_auto_start","on":false}"#,
            r#"{"type":"set_trt_mode","mode":{"mode":"count_up"}}"#,
            r#"{"type":"totally_unknown"}"#,
        ] {
            assert!(
                parse_remote_json(payload).is_err(),
                "must reject: {payload}"
            );
        }
    }

    #[test]
    fn bounds_are_enforced() {
        assert!(parse_remote_json(r#"{"type":"adjust_timer","delta_ms":999999999}"#).is_err());
        // i64::MIN has no absolute value: it must not slip past the bound.
        assert!(parse_remote_json(&format!(
            r#"{{"type":"adjust_timer","delta_ms":{}}}"#,
            i64::MIN
        ))
        .is_err());
        for edge in [MAX_ADJUST_MS, -MAX_ADJUST_MS] {
            assert!(
                parse_remote_json(&format!(r#"{{"type":"adjust_timer","delta_ms":{edge}}}"#))
                    .is_ok()
            );
        }
        let long = "x".repeat(MAX_MESSAGE_CHARS + 1);
        assert!(
            parse_remote_json(&format!(r#"{{"type":"set_message","text":"{long}"}}"#)).is_err()
        );
        assert!(parse_remote_json(
            r#"{"type":"set_message","text":"hi","auto_clear_ms":99999999}"#
        )
        .is_err());
        assert!(parse_remote_json(r#"{"type":"jump_to_index","index":999999}"#).is_err());
    }

    #[test]
    fn extra_fields_are_ignored_not_privileged() {
        // serde does not enforce deny_unknown_fields on internally-tagged
        // enums; extra fields are dropped and carry no authority.
        assert_eq!(
            parse_remote_json(r#"{"type":"start_timer","sneaky":"payload"}"#).unwrap(),
            Command::StartTimer
        );
    }

    #[test]
    fn optional_client_id_is_extracted() {
        let (id, cmd) =
            parse_remote_json_with_id(r#"{"id":"btn-7","type":"start_timer"}"#).unwrap();
        assert_eq!(id.as_deref(), Some("btn-7"));
        assert_eq!(cmd, Command::StartTimer);
        // Oversized ids are ignored (server will mint one).
        let (id, _) = parse_remote_json_with_id(&format!(
            r#"{{"id":"{}","type":"start_timer"}}"#,
            "x".repeat(200)
        ))
        .unwrap();
        assert!(id.is_none());
    }
}
