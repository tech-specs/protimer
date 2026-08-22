use serde::{Deserialize, Serialize};
use std::time::Instant;

/// A message currently shown on displays. Expiry is anchored to the monotonic
/// clock at set time; the engine clears it on tick.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayMessage {
    pub text: String,
    pub flash: bool,
    pub expires_at: Option<Instant>,
}

/// Operator-configurable preset message (bound to keys 1-9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessagePreset {
    pub text: String,
    #[serde(default)]
    pub flash: bool,
    #[serde(default)]
    pub auto_clear_ms: Option<u64>,
}

pub fn default_presets() -> Vec<MessagePreset> {
    let preset = |text: &str, flash: bool| MessagePreset {
        text: text.to_string(),
        flash,
        auto_clear_ms: None,
    };
    vec![
        preset("PLEASE WRAP UP", true),
        preset("5 MINUTES REMAINING", false),
        preset("2 MINUTES REMAINING", false),
        preset("TIME IS UP", true),
        preset("PLEASE SPEAK INTO THE MIC", false),
        preset("Q&A TIME", false),
    ]
}
