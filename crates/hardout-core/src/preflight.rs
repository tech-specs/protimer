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
            .filter(|s| s.planned.is_zero() && !s.dropped)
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

    // Schedule feasibility. Only meaningful once a rundown carries clock
    // times; duration-only shows skip this entirely.
    if let Some(check) = schedule_check(project) {
        out.push(check);
    }

    // Thresholds: red must trip at or after amber has (red <= amber), both
    // meaningful vs the shortest planned segment.
    let t = project.settings.default_thresholds;
    let shortest = segs
        .iter()
        .filter(|s| !s.dropped)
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

/// Does the plan physically fit between its hard anchors?
///
/// Every hard anchor is a promise to a third party — a satellite window, a
/// caterer, a broadcast hit — so the interesting question is whether the
/// segments leading up to one can actually finish before it. For each
/// anchor we sum the planned time since the previous anchor (or the first
/// scheduled start) and compare it to the gap on the clock.
///
/// Warnings only. An overbooked morning is a real show that the operator
/// already knows about and intends to run; preflight says it out loud and
/// gets out of the way. Returns `None` when the rundown has no clock times
/// at all, so duration-only projects see no schedule line.
fn schedule_check(project: &Project) -> Option<PreflightCheck> {
    let segs = &project.rundown.segments;
    if !segs.iter().any(|s| s.scheduled_start.is_some()) {
        return None;
    }

    let mut problems: Vec<String> = Vec::new();

    // Scheduled starts that run backwards: almost always a typo (or a show
    // crossing midnight that should be written 25:30, not 01:30).
    let mut prev: Option<(&str, crate::rundown::TimeOfDay)> = None;
    for seg in segs {
        if let Some(start) = seg.scheduled_start {
            if let Some((prev_title, prev_start)) = prev {
                if start < prev_start {
                    problems.push(format!(
                        "\"{}\" is scheduled at {}, before \"{}\" at {}",
                        seg.title,
                        start.format(),
                        prev_title,
                        prev_start.format()
                    ));
                }
            }
            prev = Some((seg.title.as_str(), start));
        }
    }

    // Anchor feasibility: planned time since the last anchor vs. the gap.
    let mut cursor: Option<crate::rundown::TimeOfDay> = None;
    let mut planned_since = std::time::Duration::ZERO;
    for seg in segs {
        if let Some(start) = seg.scheduled_start {
            if seg.anchor {
                if let Some(from) = cursor {
                    // Compared in SECONDS: durations can carry seconds (the
                    // duration parser takes MM:SS), and truncating each to
                    // whole minutes would quietly under-report the overrun.
                    let gap = start.minutes().saturating_sub(from.minutes()) as u64 * 60;
                    let planned = planned_since.as_secs();
                    if planned > gap {
                        problems.push(format!(
                            "\"{}\" is anchored at {} but the segments before it plan {} from {} ({} over)",
                            seg.title,
                            start.format(),
                            fmt_span(planned),
                            from.format(),
                            fmt_span(planned - gap),
                        ));
                    }
                }
                // An anchor restarts the arithmetic: whatever happens before
                // it, the show resumes on the clock here.
                cursor = Some(start);
                planned_since = std::time::Duration::ZERO;
            } else if cursor.is_none() {
                cursor = Some(start);
            }
        }
        if !seg.dropped {
            planned_since += seg.planned;
        }
    }

    Some(if problems.is_empty() {
        PreflightCheck::pass("schedule", "Schedule")
    } else {
        PreflightCheck::warn("schedule", "Schedule", problems.join("; "))
    })
}

/// A span of seconds as an operator would say it: `3h20m`, `20m`, `45s`.
/// Seconds show only below a minute, where they are the whole story.
fn fmt_span(total_secs: u64) -> String {
    let (h, m, s) = (total_secs / 3600, (total_secs % 3600) / 60, total_secs % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m:02}m"),
    }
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
    fn a_dropped_segment_raises_no_warnings() {
        let mut p = base_project();
        let nine = crate::rundown::TimeOfDay::from_minutes(9 * 60);
        p.rundown.segments[0].scheduled_start = Some(nine);
        p.rundown
            .segments
            .push(Segment::new("Cut", Duration::from_secs(30)));
        p.rundown.segments.push(
            Segment::new("Lunch", Duration::from_secs(1200))
                .at(crate::rundown::TimeOfDay::from_minutes(9 * 60 + 20))
                .anchored(),
        );
        let status = |p: &Project| {
            let checks = document_checks(p, &[]);
            ["rundown", "thresholds", "schedule"].map(|id| by_id(&checks, id).status)
        };
        use CheckStatus::*;
        assert_eq!(status(&p), [Pass, Warn, Warn]);
        p.rundown.segments[1].dropped = true;
        assert_eq!(status(&p), [Pass, Pass, Pass]);
        assert_eq!(p.rundown.total_planned(), Duration::from_secs(2400));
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

    fn at(title: &str, mins: u64, start: &str) -> Segment {
        Segment::new(title, Duration::from_secs(mins * 60))
            .at(crate::rundown::TimeOfDay::parse(start).unwrap())
    }

    #[test]
    fn duration_only_rundowns_get_no_schedule_line() {
        let checks = document_checks(&base_project(), &[]);
        assert!(checks.iter().all(|c| c.id != "schedule"));
    }

    #[test]
    fn a_schedule_that_fits_its_anchors_passes() {
        let mut p = base_project();
        p.rundown.segments = vec![
            at("Welcome", 30, "09:00"),
            at("Keynote", 60, "09:30"),
            at("Lunch", 60, "12:00").anchored(),
        ];
        let checks = document_checks(&p, &[]);
        assert_eq!(by_id(&checks, "schedule").status, CheckStatus::Pass);
    }

    #[test]
    fn segments_that_overrun_a_hard_anchor_warn() {
        let mut p = base_project();
        // 09:00 + 3h20m of plan lands at 12:20 — twenty minutes into lunch.
        p.rundown.segments = vec![
            at("Welcome", 20, "09:00"),
            Segment::new("Keynote", Duration::from_secs(180 * 60)),
            at("Lunch", 60, "12:00").anchored(),
        ];
        let c = by_id(&document_checks(&p, &[]), "schedule").clone();
        assert_eq!(c.status, CheckStatus::Warn);
        let detail = c.detail.unwrap();
        assert!(detail.contains("Lunch"), "{detail}");
        assert!(detail.contains("3h20m"), "{detail}");
        assert!(detail.contains("20m over"), "{detail}");
    }

    #[test]
    fn an_anchor_resets_the_arithmetic_for_the_next_one() {
        let mut p = base_project();
        // The morning overruns lunch, but the afternoon fits between lunch
        // and the 17:00 anchor — only the first anchor should be reported.
        p.rundown.segments = vec![
            at("Welcome", 240, "09:00"),
            at("Lunch", 60, "12:00").anchored(),
            Segment::new("Workshops", Duration::from_secs(120 * 60)),
            at("Awards", 30, "17:00").anchored(),
        ];
        let c = by_id(&document_checks(&p, &[]), "schedule").clone();
        assert_eq!(c.status, CheckStatus::Warn);
        let detail = c.detail.unwrap();
        assert!(detail.contains("Lunch"), "{detail}");
        assert!(!detail.contains("Awards"), "{detail}");
    }

    #[test]
    fn seconds_in_the_plan_are_not_rounded_away() {
        let mut p = base_project();
        // 09:00 + 3h00m30s lands half a minute into a noon anchor. Counting
        // in whole minutes would truncate that to exactly 3h and report the
        // morning as fitting.
        p.rundown.segments = vec![
            at("Welcome", 30, "09:00"),
            Segment::new("Keynote", Duration::from_secs(150 * 60 + 30)),
            at("Lunch", 60, "12:00").anchored(),
        ];
        let c = by_id(&document_checks(&p, &[]), "schedule").clone();
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.detail.unwrap().contains("30s over"));
    }

    #[test]
    fn scheduled_starts_running_backwards_warn() {
        let mut p = base_project();
        p.rundown.segments = vec![at("Welcome", 30, "14:00"), at("Keynote", 60, "09:30")];
        let c = by_id(&document_checks(&p, &[]), "schedule").clone();
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.detail.unwrap().contains("before"));
    }

    #[test]
    fn schedule_problems_never_block_arming() {
        let mut p = base_project();
        p.rundown.segments = vec![
            at("Welcome", 600, "09:00"),
            at("Lunch", 60, "12:00").anchored(),
        ];
        // Overbooked mornings are real shows: warn, never fail.
        assert!(document_checks(&p, &[])
            .iter()
            .all(|c| c.status != CheckStatus::Fail));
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
