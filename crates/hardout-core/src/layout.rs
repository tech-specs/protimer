use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Canvas-space rectangle. Layouts are designed on a fixed canvas
/// (1920x1080 by default) and scaled to the physical display.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    SpeakerTimer,
    Trt,
    Diff,
    Clock,
    Message,
    Logo,
    Presenter,
    NextUp,
    ProgressBar,
    Label,
}

/// Visual style. Color values are either literals ("#00ff88") or theme token
/// refs ("$green"). The special value "$timer.auto" resolves per engine phase.
/// Unknown fields round-trip so newer projects survive older builds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u32>,
    /// Font size in canvas px. `None` = auto-fit to the component rect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentInstance {
    pub id: String,
    pub kind: ComponentKind,
    pub rect: Rect,
    #[serde(default)]
    pub style: Style,
    /// Per-kind options (e.g. timer format, logo assetId, label text).
    #[serde(default)]
    pub props: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CanvasSize {
    pub w: f64,
    pub h: f64,
}

impl Default for CanvasSize {
    fn default() -> Self {
        Self {
            w: 1920.0,
            h: 1080.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub canvas: CanvasSize,
    pub components: Vec<ComponentInstance>,
    /// Unknown fields preserved on round-trip.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn default_schema() -> u32 {
    1
}

impl Layout {
    /// Built-in layouts compiled into the binary. They render through the
    /// identical pipeline as user layouts and double as schema test fixtures.
    pub fn builtins() -> Vec<Layout> {
        [
            include_str!("../layouts/stage.json"),
            include_str!("../layouts/producer.json"),
            include_str!("../layouts/minimal.json"),
            include_str!("../layouts/clock.json"),
            include_str!("../layouts/overlay.json"),
        ]
        .iter()
        .map(|s| serde_json::from_str(s).expect("built-in layout must parse"))
        .collect()
    }
}

/// Color/font tokens referenced from layout styles as "$token".
/// Rendered as CSS custom properties, so recoloring a show never touches layouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub colors: BTreeMap<String, String>,
    pub fonts: BTreeMap<String, String>,
}

impl Default for Theme {
    fn default() -> Self {
        let mut colors = BTreeMap::new();
        for (k, v) in [
            ("bg", "#000000"),
            ("fg", "#ffffff"),
            ("green", "#21c55d"),
            ("amber", "#f5a623"),
            ("red", "#ef4444"),
            ("accent", "#38bdf8"),
            ("muted", "#8a8f98"),
            ("message.bg", "#1d4ed8"),
            ("message.fg", "#ffffff"),
        ] {
            colors.insert(k.to_string(), v.to_string());
        }
        let mut fonts = BTreeMap::new();
        fonts.insert(
            "main".to_string(),
            "system-ui, 'Segoe UI', Helvetica, Arial, sans-serif".to_string(),
        );
        fonts.insert(
            "mono".to_string(),
            "'JetBrains Mono', 'Cascadia Mono', 'SF Mono', Consolas, monospace".to_string(),
        );
        Self { colors, fonts }
    }
}
