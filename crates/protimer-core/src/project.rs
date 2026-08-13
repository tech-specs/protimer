use crate::layout::{Layout, Theme};
use crate::message::{default_presets, MessagePreset};
use crate::rundown::{Rundown, Thresholds};
use crate::timer::TrtMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub venue: String,
}

/// How a physical monitor is identified across sessions. Matching order:
/// by name, then by position, then any unused monitor — projectors and DAs
/// routinely lie about their names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorRef {
    #[serde(default)]
    pub name: Option<String>,
    pub position: (i32, i32),
    pub size: (u32, u32),
}

/// One fullscreen output window and the layout it renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputConfig {
    /// Stable window id, e.g. "display-1".
    pub window_id: String,
    #[serde(default)]
    pub monitor: Option<MonitorRef>,
    pub layout_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub default_thresholds: Thresholds,
    /// Advancing to the next cue starts its timer immediately.
    #[serde(default = "default_true")]
    pub auto_start_on_advance: bool,
    #[serde(default)]
    pub trt_mode: TrtMode,
    #[serde(default = "default_presets")]
    pub message_presets: Vec<MessagePreset>,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_thresholds: Thresholds::default(),
            auto_start_on_advance: true,
            trt_mode: TrtMode::default(),
            message_presets: default_presets(),
        }
    }
}

/// The complete show document (excluding binary assets, which travel in the
/// `.ptshow` container and live in the app layer for `ptasset://` serving).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub meta: ProjectMeta,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub rundown: Rundown,
    #[serde(default)]
    pub theme: Theme,
    /// User layouts. Built-ins are referenced by id, never copied.
    #[serde(default)]
    pub layouts: Vec<Layout>,
    #[serde(default)]
    pub outputs: Vec<OutputConfig>,
}

fn default_schema() -> u32 {
    1
}

impl Default for Project {
    fn default() -> Self {
        Self {
            schema: 1,
            meta: ProjectMeta::default(),
            settings: Settings::default(),
            rundown: Rundown::default(),
            theme: Theme::default(),
            layouts: Vec::new(),
            outputs: vec![OutputConfig {
                window_id: "display-1".to_string(),
                monitor: None,
                layout_id: "builtin.stage".to_string(),
            }],
        }
    }
}

impl Project {
    /// All layouts renderable in this project: built-ins plus user layouts.
    /// User layouts shadow built-ins on id collision.
    pub fn all_layouts(&self) -> Vec<Layout> {
        let mut out = Layout::builtins();
        for user in &self.layouts {
            if let Some(slot) = out.iter_mut().find(|b| b.id == user.id) {
                *slot = user.clone();
            } else {
                out.push(user.clone());
            }
        }
        out
    }
}
