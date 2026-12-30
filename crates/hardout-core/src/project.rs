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

/// How schedule-diff treats skips, jumps, and unused planned slots.
///
/// Executable policy (see `ledger::compute_diff` tests):
/// - **FlexibleRundown** (default): only segments that held the stage count.
///   Skipped/Abandoned → 0; jumped-over never-entered segments → 0;
///   under-runs bank only when the operator advances.
/// - **FixedSchedule**: planned slots remain "due" once the operator has
///   advanced past them. Skipped and jumped-over segments charge `+planned`
///   (behind). Abandoned still → 0 (operator retreated; not a schedule fact).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulePolicy {
    #[default]
    FlexibleRundown,
    FixedSchedule,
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
    #[serde(default)]
    pub schedule_policy: SchedulePolicy,
    /// Ring a bell on the operator's computer when a segment's time runs out.
    #[serde(default)]
    pub time_up_bell: bool,
    /// A show lead's choice for getting back on time applies without asking
    /// the operator.
    #[serde(default)]
    pub lead_applies: bool,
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
            schedule_policy: SchedulePolicy::default(),
            time_up_bell: false,
            lead_applies: false,
        }
    }
}

/// The complete show document (excluding binary assets, which travel in the
/// `.hardout` container and live in the app layer for `showasset://` serving).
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
    /// User layouts that are **published** (live on stage outputs).
    /// Built-ins are referenced by id, never copied. Editor saves never
    /// write here — see `layout_drafts`.
    #[serde(default)]
    pub layouts: Vec<Layout>,
    /// Unpublished editor work. Same ids as published layouts (or brand-new
    /// ids not yet published). Live displays ignore this list entirely —
    /// they only render `layouts` (+ builtins) until an intentional publish.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_drafts: Vec<Layout>,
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
            layout_drafts: Vec::new(),
            outputs: vec![OutputConfig {
                window_id: "display-1".to_string(),
                monitor: None,
                layout_id: "builtin.stage".to_string(),
            }],
        }
    }
}

impl Project {
    /// Published layouts renderable on live outputs: built-ins plus user
    /// published layouts. Drafts are intentionally excluded — displays must
    /// never see unpublished editor work.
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

    /// Resolve the working copy for the editor: draft if present, else the
    /// published layout (or builtin). Does not mutate the project.
    pub fn layout_for_edit(&self, id: &str) -> Option<Layout> {
        if let Some(d) = self.layout_drafts.iter().find(|l| l.id == id) {
            return Some(d.clone());
        }
        self.all_layouts().into_iter().find(|l| l.id == id)
    }

    pub fn has_unpublished_draft(&self, id: &str) -> bool {
        self.layout_drafts.iter().any(|l| l.id == id)
    }
}
