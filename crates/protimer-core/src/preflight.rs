//! Show Mode preflight — the DOCUMENT half (PR review §19).
//!
//! Pure functions over the project so policy is testable without Tauri or a
//! filesystem. The app layer appends runtime checks (autosave writability,
//! display liveness, monitor connectivity, LAN state, sleep inhibition) and
//! presents the combined report before arming Show Mode.
//!
//! Philosophy per the review: warnings are overridable by the operator;
//! `Fail` is reserved for unsafe/impossible conditions. Document problems
//! are never impossible to show through, so everything here is Pass/Warn.

use crate::layout::Layout;
use crate::project::Project;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

/// One preflight line item, stable-id'd so UIs can order/annotate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflightCheck {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    /// Present when status != Pass: what specifically is wrong.
    pub detail: Option<String>,
}

impl PreflightCheck {
    pub fn pass(id: &str, label: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            status: CheckStatus::Pass,
            detail: None,
        }
    }
    pub fn warn(id: &str, label: &str, detail: String) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            status: CheckStatus::Warn,
            detail: Some(detail),
        }
    }
}

/// Document-level checks: rundown shape, thresholds, output→layout
/// resolution, asset references. Deterministic and side-effect free.
pub fn document_checks(project: &Project, asset_ids: &[String]) -> Vec<PreflightCheck> {
    let mut out = Vec::new();

    // Rundown
    let segs = &project.rundown.segments;
    if segs.is_empty() {
        out.push(PreflightCheck::warn(
            "rundown",
            "Rundown",
            "no segments — nothing to run".into(),
        ));
    } else {
        let zero: Vec<_> = segs
            .iter()
            .filter(|s| s.planned.is_zero())
            .map(|s| s.title.clone())
            .collect();
        if zero.is_empty() {
            out.push(PreflightCheck::pass("rundown", "Rundown"));
        } else {
            out.push(PreflightCheck::warn(
                "rundown",
                "Rundown",
                format!("segments with zero planned time: {}", zero.join(", ")),
            ));
        }
    }

    // Thresholds: red must trip at or after amber has (red <= amber), both
    // meaningful vs the shortest planned segment.
    let t = project.settings.default_thresholds;
    let shortest = segs
        .iter()
        .map(|s| s.planned)
        .filter(|d| !d.is_zero())
        .min();
    if t.red_remaining > t.amber_remaining {
        out.push(PreflightCheck::warn(
            "thresholds",
            "Color thresholds",
            "red threshold is above amber — displays would skip amber".into(),
        ));
    } else if shortest.is_some_and(|s| t.amber_remaining >= s) {
        out.push(PreflightCheck::warn(
            "thresholds",
            "Color thresholds",
            "amber threshold exceeds the shortest segment — it would start amber".into(),
        ));
    } else {
        out.push(PreflightCheck::pass("thresholds", "Color thresholds"));
    }

    // Outputs and layout resolution (builtin layouts always resolve).
    if project.outputs.is_empty() {
        out.push(PreflightCheck::warn(
            "outputs",
            "Stage outputs",
            "no outputs configured — no stage display will show the timer".into(),
        ));
    } else {
        let builtin_ids: Vec<String> = Layout::builtins().into_iter().map(|l| l.id).collect();
        let missing: Vec<_> = project
            .outputs
            .iter()
            .filter(|o| {
                !project.layouts.iter().any(|l| l.id == o.layout_id)
                    && !builtin_ids.contains(&o.layout_id)
            })
            .map(|o| format!("{} → {}", o.window_id, o.layout_id))
            .collect();
        if missing.is_empty() {
            out.push(PreflightCheck::pass("outputs", "Stage outputs"));
        } else {
            out.push(PreflightCheck::warn(
                "outputs",
                "Stage outputs",
                format!(
                    "outputs assigned to unknown layouts (will fall back): {}",
                    missing.join(", ")
                ),
            ));
        }
    }

    // Asset references: image components pointing at assets we don't hold.
    let mut broken = Vec::new();
    let builtin = Layout::builtins();
    for layout in project.layouts.iter().chain(builtin.iter()) {
        // Only layouts actually assigned to an output matter for the show.
        if !project.outputs.iter().any(|o| o.layout_id == layout.id) {
            continue;
        }
        for comp in &layout.components {
            // Logo components reference assets via props.assetId.
            if let Some(asset_id) = comp.props.get("assetId").and_then(|v| v.as_str()) {
                if !asset_ids.iter().any(|a| a == asset_id) {
                    broken.push(format!("{}: {}", layout.id, asset_id));
                }
            }
        }
    }
    if broken.is_empty() {
        out.push(PreflightCheck::pass("assets", "Logo / image assets"));
    } else {
        out.push(PreflightCheck::warn(
            "assets",
            "Logo / image assets",
            format!(
                "missing assets referenced by live layouts: {}",
                broken.join(", ")
            ),
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundown::Segment;
    use std::time::Duration;

    fn base_project() -> Project {
        let mut p = Project::default();
        p.rundown
            .segments
            .push(Segment::new("Keynote", Duration::from_secs(1200)));
        p
    }

    fn by_id<'a>(checks: &'a [PreflightCheck], id: &str) -> &'a PreflightCheck {
        checks.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn healthy_project_passes_document_checks() {
        let mut p = base_project();
        p.outputs.push(crate::project::OutputConfig {
            window_id: "display-1".into(),
            monitor: None,
            layout_id: "builtin.stage".into(),
        });
        let checks = document_checks(&p, &[]);
        for id in ["rundown", "thresholds", "outputs"] {
            assert_eq!(by_id(&checks, id).status, CheckStatus::Pass, "{id}");
        }
    }

    #[test]
    fn empty_rundown_and_no_outputs_warn() {
        // Default projects ship with display-1; clear it to test the branch.
        let mut p = Project::default();
        p.outputs.clear();
        let checks = document_checks(&p, &[]);
        assert_eq!(by_id(&checks, "rundown").status, CheckStatus::Warn);
        assert_eq!(by_id(&checks, "outputs").status, CheckStatus::Warn);
    }

    #[test]
    fn inverted_thresholds_warn() {
        let mut p = base_project();
        p.settings.default_thresholds.amber_remaining = Duration::from_secs(30);
        p.settings.default_thresholds.red_remaining = Duration::from_secs(120);
        let checks = document_checks(&p, &[]);
        let c = by_id(&checks, "thresholds");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.detail.as_ref().unwrap().contains("red"));
    }

    #[test]
    fn amber_longer_than_shortest_segment_warns() {
        let mut p = base_project();
        p.rundown
            .segments
            .push(Segment::new("Lightning", Duration::from_secs(60)));
        p.settings.default_thresholds.amber_remaining = Duration::from_secs(120);
        p.settings.default_thresholds.red_remaining = Duration::from_secs(30);
        let checks = document_checks(&p, &[]);
        assert_eq!(by_id(&checks, "thresholds").status, CheckStatus::Warn);
    }

    #[test]
    fn unknown_layout_assignment_warns_but_builtins_pass() {
        let mut p = base_project();
        p.outputs.push(crate::project::OutputConfig {
            window_id: "display-1".into(),
            monitor: None,
            layout_id: "deleted-custom-layout".into(),
        });
        let checks = document_checks(&p, &[]);
        let c = by_id(&checks, "outputs");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.detail.as_ref().unwrap().contains("deleted-custom-layout"));
    }
}
