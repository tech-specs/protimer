//! Wire-format contract tests. These golden fixtures are ALSO parsed by the
//! frontend's vitest suite (ui/src/lib/types.test.ts), giving a two-sided
//! Rust<->TypeScript contract check without codegen machinery.
//!
//! Run with UPDATE_GOLDENS=1 to (re)write fixtures.

use hardout_core::*;
use std::path::Path;
use std::time::{Duration, Instant};

fn golden(name: &str, value: &impl serde::Serialize) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wire");
    let path = dir.join(format!("{name}.json"));
    let pretty = serde_json::to_string_pretty(value).unwrap();
    if std::env::var("UPDATE_GOLDENS").is_ok() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, pretty + "\n").unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing golden {name}; run with UPDATE_GOLDENS=1"))
        // Robust against CRLF checkouts regardless of git config.
        .replace("\r\n", "\n");
    assert_eq!(
        pretty.trim(),
        expected.trim(),
        "wire format drifted for {name}; if intentional, re-run with UPDATE_GOLDENS=1 \
         and update ui/src/lib/types.ts to match"
    );
}

#[test]
fn command_variants() {
    let seg_id = SegmentId(uuid::Uuid::nil());
    let cmds: Vec<(&str, Command)> = vec![
        ("cmd_start_timer", Command::StartTimer),
        ("cmd_toggle_timer", Command::ToggleTimer),
        (
            "cmd_adjust_timer",
            Command::AdjustTimer { delta_ms: -60000 },
        ),
        ("cmd_next_cue", Command::NextCue),
        ("cmd_jump_to_cue", Command::JumpToCue { id: seg_id }),
        ("cmd_jump_to_index", Command::JumpToIndex { index: 2 }),
        (
            "cmd_set_trt_mode",
            Command::SetTrtMode {
                mode: TrtMode::CountDown {
                    from: Duration::from_secs(3600),
                },
            },
        ),
        (
            "cmd_set_message",
            Command::SetMessage {
                text: "PLEASE WRAP UP".into(),
                flash: true,
                auto_clear_ms: Some(30000),
            },
        ),
        ("cmd_clear_message", Command::ClearMessage),
        ("cmd_blackout", Command::Blackout { on: true }),
        ("cmd_set_time_up_bell", Command::SetTimeUpBell { on: true }),
        (
            "cmd_apply_recovery",
            Command::ApplyRecovery {
                stamp: uuid::Uuid::nil(),
                cuts: vec![Cut {
                    id: seg_id,
                    planned: Duration::from_secs(300),
                    dropped: false,
                }],
            },
        ),
        (
            "cmd_request_recovery",
            Command::RequestRecovery {
                stamp: uuid::Uuid::nil(),
                cuts: vec![Cut {
                    id: seg_id,
                    planned: Duration::from_secs(300),
                    dropped: true,
                }],
                by: "Dana".into(),
            },
        ),
        ("cmd_undo_recovery", Command::UndoRecovery),
        ("cmd_restore_originals", Command::RestoreOriginals),
        ("cmd_decline_recovery", Command::DeclineRecovery),
        ("cmd_set_lead_applies", Command::SetLeadApplies { on: true }),
        (
            "cmd_assign_layout",
            Command::AssignLayout {
                window: "display-1".into(),
                layout_id: "builtin.stage".into(),
            },
        ),
        (
            "cmd_publish_layout",
            Command::PublishLayout {
                id: "user.stage".into(),
            },
        ),
        (
            "cmd_discard_layout_draft",
            Command::DiscardLayoutDraft {
                id: "user.stage".into(),
            },
        ),
    ];
    for (name, cmd) in &cmds {
        golden(name, cmd);
        // Every command must round-trip.
        let json = serde_json::to_string(cmd).unwrap();
        let _back: Command = serde_json::from_str(&json).unwrap();
    }
}

#[test]
fn snapshot_shape() {
    let mut project = Project::default();
    let mut seg = Segment::new("Keynote", Duration::from_secs(1200));
    seg.id = SegmentId(uuid::Uuid::nil());
    seg.presenter = "Dr. Example".into();
    let mut seg2 = Segment::new("Q&A", Duration::from_secs(300));
    seg2.id = SegmentId(uuid::Uuid::from_u128(1));
    project.rundown.segments = vec![seg, seg2];

    let mut engine = Engine::new(project);
    let t0 = Instant::now();
    engine.apply(Command::StartTrt, t0);
    engine.apply(Command::StartTimer, t0);
    engine.apply(
        Command::SetMessage {
            text: "SMILE".into(),
            flash: false,
            auto_clear_ms: Some(10_000),
        },
        t0,
    );
    let t1 = t0 + Duration::from_secs(100);
    let snap = engine.snapshot(t1, 1_755_000_000_000);
    golden("snapshot", &snap);
    let json = serde_json::to_string(&snap).unwrap();
    let _back: StateSnapshot = serde_json::from_str(&json).unwrap();
}

#[test]
fn crew_view_shape() {
    let mut project = Project::default();
    project.meta.name = "Demo Show".into();
    let mut first = Segment::new("Keynote", Duration::from_secs(1200)).at(TimeOfDay(540));
    first.id = SegmentId(uuid::Uuid::nil());
    first.presenter = "Dr. Example".into();
    let mut second = Segment::new("Satellite", Duration::from_secs(300))
        .at(TimeOfDay(560))
        .anchored();
    second.id = SegmentId(uuid::Uuid::from_u128(1));
    project.rundown.segments = vec![first, second];

    let mut engine = Engine::new(project);
    let t0 = Instant::now();
    engine.apply(Command::StartTimer, t0);
    // 09:12, seven minutes in: five minutes too long for the 09:20 anchor.
    let view = engine.crew_view(t0 + Duration::from_secs(420), Some(33_120_000));
    assert_eq!(view.items[1].cut_needed_ms, 300_000);
    golden("crew_view", &view);
    let json = serde_json::to_string(&view).unwrap();
    let _back: CrewView = serde_json::from_str(&json).unwrap();
}

#[test]
fn recovery_shape() {
    let id = |n| SegmentId(uuid::Uuid::from_u128(n));
    let mut segments = vec![
        Segment::new("Keynote", Duration::from_secs(1200)).at(TimeOfDay(540)),
        Segment::new("Panel", Duration::from_secs(900)),
        Segment::new("Satellite", Duration::from_secs(300))
            .at(TimeOfDay(575))
            .anchored(),
    ];
    for (n, seg) in segments.iter_mut().enumerate() {
        seg.id = id(n as u128);
    }
    let mut project = Project::default();
    project.rundown.segments = segments;

    let mut engine = Engine::new(project);
    let t0 = Instant::now();
    engine.apply(Command::StartTimer, t0);
    // 09:04: four minutes too much for the 09:35 anchor.
    let now_ms = Some(32_640_000);
    let options = engine.recovery(t0, now_ms);
    engine.apply(
        Command::RequestRecovery {
            stamp: options.stamp,
            cuts: options.options[0].cuts.clone(),
            by: "Dana".into(),
        },
        t0,
    );
    let mut view = engine.recovery(t0, now_ms);
    assert_eq!(view.goals[0].over_ms, 240_000);
    view.stamp = uuid::Uuid::nil();
    golden("recovery", &view);
    let json = serde_json::to_string(&view).unwrap();
    let back: RecoveryView = serde_json::from_str(&json).unwrap();
    assert_eq!(back, view);
}

#[test]
fn layout_and_theme_shape() {
    golden("theme_default", &Theme::default());
    let stage = Layout::builtins()
        .into_iter()
        .find(|l| l.id == "builtin.stage")
        .unwrap();
    golden("layout_stage", &stage);
}

#[test]
fn project_shape() {
    let mut p = Project::default();
    p.meta.name = "Demo Show".into();
    let mut seg = Segment::new("Opening", Duration::from_secs(600));
    seg.id = SegmentId(uuid::Uuid::nil());
    p.rundown.segments = vec![seg];
    golden("project", &p);
    let json = serde_json::to_string(&p).unwrap();
    let _back: Project = serde_json::from_str(&json).unwrap();
}
