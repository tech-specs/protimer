use hardout_core::engine::RuntimeState;
use hardout_core::*;
use std::time::{Duration, Instant};

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// A controllable clock for deterministic tests.
struct Clock {
    t: Instant,
}

impl Clock {
    fn new() -> Self {
        Self { t: Instant::now() }
    }
    fn advance(&mut self, d: Duration) -> Instant {
        self.t += d;
        self.t
    }
    fn now(&self) -> Instant {
        self.t
    }
}

fn project_3seg() -> Project {
    let mut p = Project::default();
    p.rundown.segments = vec![
        Segment::new("Opening", secs(600)),
        Segment::new("Keynote", secs(1200)),
        Segment::new("Q&A", secs(300)),
    ];
    p
}

fn engine() -> (Engine, Clock) {
    (Engine::new(project_3seg()), Clock::new())
}

#[test]
fn pause_resume_accumulates() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(10));
    e.apply(Command::PauseTimer, c.now());
    // Time passing while paused must not count.
    c.advance(secs(1000));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.elapsed_ms, 10_000);
    assert!(!snap.timer.running);

    e.apply(Command::StartTimer, c.now());
    c.advance(secs(5));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.elapsed_ms, 15_000);
    assert!(snap.timer.running);
}

#[test]
fn start_with_no_cue_selects_first() {
    let (mut e, c) = engine();
    let events = e.apply(Command::StartTimer, c.now());
    assert!(events.contains(&Event::CueChanged { index: Some(0) }));
    assert!(events.contains(&Event::TimerStarted));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, Some(0));
    assert_eq!(snap.cue.current.unwrap().title, "Opening");
    assert_eq!(snap.cue.next.unwrap().title, "Keynote");
}

#[test]
fn adjust_extends_remaining_not_elapsed() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(100));
    e.apply(Command::AdjustTimer { delta_ms: 60_000 }, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.elapsed_ms, 100_000);
    // 600s allotted - 100s elapsed + 60s granted = 560s remaining
    assert_eq!(snap.timer.remaining_ms, 560_000);
    assert_eq!(snap.timer.adjustment_ms, 60_000);
}

#[test]
fn adjust_across_zero_changes_phase() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(590)); // 10s remaining -> Red (default red at 60s)
    assert_eq!(e.snapshot(c.now(), 0).timer.phase, Phase::Red);
    // Take away a minute: now 50s over.
    let events = e.apply(Command::AdjustTimer { delta_ms: -60_000 }, c.now());
    assert!(events.contains(&Event::PhaseChanged {
        phase: Phase::Overtime
    }));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.remaining_ms, -50_000);
    assert_eq!(snap.timer.phase, Phase::Overtime);
    // Give back two minutes: 70s remaining -> Amber? No: 70s > 60s red, <= 120s amber
    e.apply(Command::AdjustTimer { delta_ms: 120_000 }, c.now());
    assert_eq!(e.snapshot(c.now(), 0).timer.phase, Phase::Amber);
}

#[test]
fn threshold_phase_ordering() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.phase, Phase::Green);

    c.advance(secs(480)); // 120s remaining => amber boundary is inclusive
    let events = e.tick(c.now());
    assert!(events.contains(&Event::PhaseChanged {
        phase: Phase::Amber
    }));

    c.advance(secs(60)); // 60s remaining => red boundary inclusive
    let events = e.tick(c.now());
    assert!(events.contains(&Event::PhaseChanged { phase: Phase::Red }));

    c.advance(secs(61)); // -1s => overtime
    let events = e.tick(c.now());
    assert!(events.contains(&Event::PhaseChanged {
        phase: Phase::Overtime
    }));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.remaining_ms, -1_000);
}

#[test]
fn overtime_counts_negative() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700)); // 100s over on a 600s segment
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.remaining_ms, -100_000);
    assert_eq!(snap.timer.phase, Phase::Overtime);
}

#[test]
fn diff_over_under_scenarios() {
    let (mut e, mut c) = engine();
    // Segment 1 (600s planned) runs 700s: 100s over.
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700));
    // While still talking, over-run counts live:
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 100_000);
    e.apply(Command::NextCue, c.now());
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 100_000);

    // Segment 2 (1200s planned) runs 900s: 300s under. Under-run is NOT
    // banked while the speaker still holds the stage...
    c.advance(secs(900));
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 100_000);
    // ...but lands the moment the operator advances.
    e.apply(Command::NextCue, c.now());
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 100_000 - 300_000);
}

#[test]
fn diff_ignores_skipped_segments() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(600)); // exactly on time
                          // Jump straight to Q&A (index 2), skipping Keynote entirely.
    e.apply(Command::JumpToIndex { index: 2 }, c.now());
    let snap = e.snapshot(c.now(), 0);
    // Keynote contributes nothing: not run, not planned against.
    assert_eq!(snap.diff_ms, 0);
    assert_eq!(snap.cue.index, Some(2));
}

#[test]
fn prev_cue_discards_and_redoes() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(650)); // 50s over
    e.apply(Command::NextCue, c.now());
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 50_000);

    c.advance(secs(30));
    // Go back: segment 2's progress dropped, segment 1's record removed.
    e.apply(Command::PrevCue, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, Some(0));
    assert_eq!(snap.diff_ms, 0);
    assert_eq!(snap.timer.elapsed_ms, 0);
    assert!(!snap.timer.running, "going back must not auto-start");
}

#[test]
fn rerun_replaces_record() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700)); // 100s over
    e.apply(Command::NextCue, c.now());
    c.advance(secs(10));
    // Jump back to segment 0 and run it again, on time this time.
    e.apply(Command::JumpToIndex { index: 0 }, c.now());
    c.advance(secs(600));
    e.apply(Command::JumpToIndex { index: 1 }, c.now());
    // Only the re-run record counts; segment 2's 10s got recorded when jumping away.
    let snap = e.snapshot(c.now(), 0);
    // seg0 re-run: 600 vs 600 = 0. seg1 first pass: 10s vs 1200s = -1190s... but
    // jumping back to seg1 removed that record too (rerun replaces).
    assert_eq!(snap.diff_ms, 0);
}

#[test]
fn trt_runs_independently_of_timer() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTrt, c.now());
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(100));
    e.apply(Command::PauseTimer, c.now()); // speaker paused; TRT keeps going
    c.advance(secs(50));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.elapsed_ms, 100_000);
    assert_eq!(snap.trt.elapsed_ms, 150_000);
    assert!(snap.trt.running);
}

#[test]
fn trt_countdown_mode() {
    let (mut e, mut c) = engine();
    e.apply(
        Command::SetTrtMode {
            mode: TrtMode::CountDown { from: secs(3600) },
        },
        c.now(),
    );
    e.apply(Command::StartTrt, c.now());
    c.advance(secs(600));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.trt.remaining_ms, Some(3_000_000));
    // Past the end it goes negative, like the speaker timer.
    c.advance(secs(3300));
    assert_eq!(e.snapshot(c.now(), 0).trt.remaining_ms, Some(-300_000));
}

#[test]
fn pause_all_pauses_both() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTrt, c.now());
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(10));
    e.apply(Command::PauseAll, c.now());
    c.advance(secs(100));
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.timer.elapsed_ms, 10_000);
    assert_eq!(snap.trt.elapsed_ms, 10_000);
}

#[test]
fn message_lifecycle_and_expiry() {
    let (mut e, mut c) = engine();
    e.apply(
        Command::SetMessage {
            text: "WRAP UP".into(),
            flash: true,
            auto_clear_ms: Some(5_000),
        },
        c.now(),
    );
    let snap = e.snapshot(c.now(), 0);
    let msg = snap.message.unwrap();
    assert_eq!(msg.text, "WRAP UP");
    assert!(msg.flash);
    assert_eq!(msg.expires_in_ms, Some(5_000));

    c.advance(secs(4));
    assert!(e.tick(c.now()).is_empty());
    c.advance(secs(2));
    let events = e.tick(c.now());
    assert!(events.contains(&Event::MessageCleared));
    assert!(e.snapshot(c.now(), 0).message.is_none());
}

#[test]
fn remove_current_segment_is_safe() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(5));
    let id = e.project().rundown.segments[0].id;
    e.apply(Command::RemoveSegment { id }, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, None);
    assert_eq!(snap.cue.total, 2);
    assert_eq!(snap.timer.elapsed_ms, 0);
    assert_eq!(snap.timer.phase, Phase::Idle);
}

#[test]
fn remove_earlier_segment_shifts_index() {
    let (mut e, mut c) = engine();
    e.apply(Command::JumpToIndex { index: 1 }, c.now());
    c.advance(secs(1));
    let id = e.project().rundown.segments[0].id;
    e.apply(Command::RemoveSegment { id }, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, Some(0));
    assert_eq!(snap.cue.current.unwrap().title, "Keynote");
    // Timer kept running across the edit.
    assert_eq!(snap.timer.elapsed_ms, 1_000);
}

#[test]
fn move_segment_tracks_current() {
    let (mut e, c) = engine();
    e.apply(Command::JumpToIndex { index: 1 }, c.now());
    let id = e.project().rundown.segments[0].id;
    e.apply(Command::MoveSegment { id, to: 2 }, c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.cue.current.unwrap().title, "Keynote");
    assert_eq!(snap.cue.index, Some(0));
}

#[test]
fn per_segment_threshold_override() {
    let (mut e, mut c) = engine();
    let mut p = project_3seg();
    p.rundown.segments[0].thresholds = Some(Thresholds {
        amber_remaining: secs(300),
        red_remaining: secs(100),
    });
    e.apply(Command::LoadProject { project: p }, c.now());
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(350)); // 250s remaining: below segment amber(300), above red(100)
    assert_eq!(e.snapshot(c.now(), 0).timer.phase, Phase::Amber);
}

#[test]
fn blackout_and_flash() {
    let (mut e, c) = engine();
    e.apply(Command::Blackout { on: true }, c.now());
    let s1 = e.snapshot(c.now(), 0);
    assert!(s1.blackout);
    e.apply(Command::FlashDisplays, c.now());
    e.apply(Command::FlashDisplays, c.now());
    let s2 = e.snapshot(c.now(), 0);
    assert_eq!(s2.flash_seq, s1.flash_seq + 2);
}

#[test]
fn snapshot_seq_is_monotonic() {
    let (mut e, c) = engine();
    let a = e.snapshot(c.now(), 0).seq;
    let b = e.snapshot(c.now(), 0).seq;
    assert!(b > a);
}

#[test]
fn runtime_export_restore_round_trip() {
    // Recovery always pairs the runtime with the MATCHING project (content
    // identity, see hardout-persist), so segment ids are preserved.
    let project = project_3seg();
    let mut e = Engine::new(project.clone());
    let mut c = Clock::new();
    e.apply(Command::StartTrt, c.now());
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700));
    e.apply(Command::NextCue, c.now()); // records 100s over
    c.advance(secs(60));
    e.apply(Command::AdjustTimer { delta_ms: 30_000 }, c.now());

    let rs = e.export_runtime(c.now(), 1_000_000);
    let json = serde_json::to_string(&rs).unwrap();
    let rs2: RuntimeState = serde_json::from_str(&json).unwrap();

    // Fresh engine, same project (as after an app restart + project reload).
    let mut e2 = Engine::new(project);
    // Operator opts to include 90s of downtime.
    e2.restore_runtime(&rs2, secs(90));
    let snap = e2.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, Some(1));
    assert_eq!(snap.timer.elapsed_ms, 60_000 + 90_000);
    assert_eq!(snap.timer.adjustment_ms, 30_000);
    assert_eq!(snap.trt.elapsed_ms, 760_000 + 90_000);
    assert_eq!(snap.diff_ms, 100_000);
    assert!(!snap.timer.running, "clocks come back paused");
    assert!(!snap.trt.running);
}

#[test]
fn ledger_preserves_history_across_prev() {
    use hardout_core::RunOutcome;
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(650)); // 50 over on "Opening"
    e.apply(Command::NextCue, c.now());
    c.advance(secs(30)); // 30s into "Keynote"
    e.apply(Command::PrevCue, c.now());

    // Nothing was erased: Opening's over-run and Keynote's abandoned 30s are
    // both still facts, plus the fresh live run for Opening.
    let ledger = e.ledger();
    assert_eq!(ledger.len(), 3);
    assert_eq!(ledger[0].outcome, RunOutcome::Completed);
    assert_eq!(ledger[0].actual, secs(650));
    assert_eq!(ledger[1].outcome, RunOutcome::Abandoned);
    assert_eq!(ledger[1].actual, secs(30), "abandoned time is preserved");
    assert_eq!(ledger[2].outcome, RunOutcome::Live);
    // ...but the effective schedule matches the old destructive semantics.
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 0);
}

#[test]
fn ledger_keeps_both_occurrences_on_rerun() {
    use hardout_core::RunOutcome;
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700));
    e.apply(Command::NextCue, c.now()); // Opening completed +100
    e.apply(Command::JumpToIndex { index: 0 }, c.now()); // re-run Opening
    c.advance(secs(600));
    e.apply(Command::NextCue, c.now()); // Opening completed again, on time

    let opening_runs: Vec<_> = e.ledger().iter().filter(|r| r.title == "Opening").collect();
    assert_eq!(opening_runs.len(), 2, "both occurrences are history");
    assert_eq!(opening_runs[0].actual, secs(700));
    assert_eq!(opening_runs[1].actual, secs(600));
    assert!(opening_runs
        .iter()
        .all(|r| r.outcome == RunOutcome::Completed));
    // Latest run is effective: +0, not +100.
    let snap = e.snapshot(c.now(), 0);
    assert_eq!(snap.diff_ms, 0);
}

#[test]
fn ledger_records_skip_outcome() {
    use hardout_core::RunOutcome;
    let (mut e, mut c) = engine();
    let mut p = project_3seg();
    p.settings.auto_start_on_advance = false;
    e.apply(Command::LoadProject { project: p }, c.now());
    e.apply(Command::NextCue, c.now()); // arm Opening, never start it
    c.advance(secs(5));
    e.apply(Command::NextCue, c.now()); // advance past untouched

    assert_eq!(e.ledger()[0].outcome, RunOutcome::Skipped);
    assert_eq!(e.ledger()[0].actual, secs(0));
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 0);
}

#[test]
fn removed_segment_runs_are_retained_but_not_counted() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700));
    e.apply(Command::NextCue, c.now()); // Opening completed +100
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 100_000);

    let opening_id = e.project().rundown.segments[0].id;
    e.apply(Command::RemoveSegment { id: opening_id }, c.now());
    // The run is still in history...
    assert!(e.ledger().iter().any(|r| r.title == "Opening"));
    // ...but the segment left the plan, so it no longer counts.
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 0);
}

#[test]
fn restore_finds_cue_by_id_after_rundown_edit() {
    // The rundown gained a segment at the front between checkpoint and
    // recovery; the stable SegmentId must win over the stale index.
    let (mut e, mut c) = engine();
    e.apply(Command::JumpToIndex { index: 1 }, c.now()); // live on "Keynote"
    c.advance(secs(30));
    let rs = e.export_runtime(c.now(), 0);
    assert_eq!(rs.current_index, Some(1));
    assert!(rs.current_segment_id.is_some());

    let mut edited = project_3seg();
    // Same segments (fresh ids) plus the checkpointed Keynote id re-inserted
    // at a DIFFERENT position.
    let keynote_id = rs.current_segment_id.unwrap();
    let mut keynote = Segment::new("Keynote", secs(1200));
    keynote.id = keynote_id;
    edited.rundown.segments.insert(0, keynote);

    let mut e2 = Engine::new(edited);
    e2.restore_runtime(&rs, Duration::ZERO);
    let snap = e2.snapshot(c.now(), 0);
    assert_eq!(snap.cue.index, Some(0), "found by id, not by stale index");
    assert_eq!(snap.cue.current.unwrap().title, "Keynote");
    assert_eq!(snap.timer.elapsed_ms, 30_000);
}

#[test]
fn next_at_last_segment_is_noop() {
    let (mut e, mut c) = engine();
    e.apply(Command::JumpToIndex { index: 2 }, c.now());
    c.advance(secs(10));
    let events = e.apply(Command::NextCue, c.now());
    assert!(events.is_empty());
    assert_eq!(e.snapshot(c.now(), 0).cue.index, Some(2));
}

#[test]
fn flexible_policy_ignores_jumped_over_and_skipped() {
    // Executable docs for SchedulePolicy::FlexibleRundown (default).
    let (mut e, mut c) = engine();
    assert_eq!(
        e.project().settings.schedule_policy,
        SchedulePolicy::FlexibleRundown
    );
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(600)); // Opening on time
    e.apply(Command::JumpToIndex { index: 2 }, c.now()); // skip Keynote
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, 0);
}

#[test]
fn fixed_policy_charges_jumped_over_and_skipped() {
    let (mut e, mut c) = engine();
    e.apply(
        Command::SetSchedulePolicy {
            policy: SchedulePolicy::FixedSchedule,
        },
        c.now(),
    );

    // Jump over Keynote (1200s): Fixed charges +planned for the unused slot.
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(600));
    e.apply(Command::JumpToIndex { index: 2 }, c.now());
    assert_eq!(
        e.snapshot(c.now(), 0).diff_ms,
        1_200_000,
        "jumped-over Keynote counts as +planned behind"
    );

    // Skipped (entered, never started) also charges +planned under Fixed.
    let mut p = project_3seg();
    p.settings.auto_start_on_advance = false;
    p.settings.schedule_policy = SchedulePolicy::FixedSchedule;
    e.apply(Command::LoadProject { project: p }, c.now());
    e.apply(Command::NextCue, c.now()); // arm Opening
    e.apply(Command::NextCue, c.now()); // skip Opening untouched
    assert_eq!(e.ledger()[0].outcome, RunOutcome::Skipped);
    assert_eq!(
        e.snapshot(c.now(), 0).diff_ms,
        600_000,
        "skipped Opening charges full planned under Fixed"
    );
}

#[test]
fn show_mode_blocks_structural_and_unconfirmed_reset() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(30));
    e.apply(
        Command::SetShowMode {
            mode: ShowMode::Show,
        },
        c.now(),
    );
    assert_eq!(e.snapshot(c.now(), 0).show_mode, ShowMode::Show);

    // Live transport still works.
    let ev = e.apply(Command::PauseTimer, c.now());
    assert!(ev.contains(&Event::TimerPaused));
    let ev = e.apply(Command::PauseAll, c.now());
    assert!(ev
        .iter()
        .all(|e| !matches!(e, Event::CommandRejected { .. })));

    // Unconfirmed reset rejected.
    let ev = e.apply(Command::ResetTimer { confirm: false }, c.now());
    assert!(matches!(
        &ev[0],
        Event::CommandRejected { reason } if reason.contains("confirm")
    ));
    assert_eq!(e.snapshot(c.now(), 0).timer.elapsed_ms, 30_000);

    // Confirmed reset allowed.
    let ev = e.apply(Command::ResetTimer { confirm: true }, c.now());
    assert!(ev.contains(&Event::TimerReset));
    assert_eq!(e.snapshot(c.now(), 0).timer.elapsed_ms, 0);

    // Structural blocked.
    let id = e.project().rundown.segments[0].id;
    let ev = e.apply(Command::RemoveSegment { id }, c.now());
    assert!(matches!(&ev[0], Event::CommandRejected { .. }));
    assert_eq!(e.project().rundown.segments.len(), 3);

    let ev = e.apply(
        Command::LoadProject {
            project: Project::default(),
        },
        c.now(),
    );
    assert!(matches!(&ev[0], Event::CommandRejected { .. }));
    assert_eq!(e.project().rundown.segments.len(), 3);

    // Exit Show Mode unlocks structural edits.
    e.apply(
        Command::SetShowMode {
            mode: ShowMode::Setup,
        },
        c.now(),
    );
    let ev = e.apply(Command::RemoveSegment { id }, c.now());
    assert!(ev.contains(&Event::RundownChanged));
    assert_eq!(e.project().rundown.segments.len(), 2);
}

#[test]
fn layout_draft_save_does_not_mutate_live_or_bump_layout_rev() {
    let (mut e, c) = engine();
    let before = e.snapshot(c.now(), 0).layout_rev;

    let mut layout = Layout::builtins()
        .into_iter()
        .find(|l| l.id == "builtin.stage")
        .unwrap();
    layout.id = "user.stage".into();
    layout.name = "Stage draft".into();
    layout.components.clear();

    let ev = e.apply(
        Command::UpsertLayout {
            layout: layout.clone(),
        },
        c.now(),
    );
    assert!(ev.contains(&Event::LayoutDraftChanged));
    assert_eq!(
        e.snapshot(c.now(), 0).layout_rev,
        before,
        "draft save must not bump layout_rev"
    );
    assert!(
        e.project().layouts.is_empty(),
        "published list stays empty until publish"
    );
    assert_eq!(e.project().layout_drafts.len(), 1);
    assert_eq!(e.project().layout_drafts[0].name, "Stage draft");
    // Displays resolve published (+ builtins) only.
    assert!(e
        .project()
        .all_layouts()
        .iter()
        .all(|l| l.id != "user.stage"));
}

#[test]
fn publish_layout_promotes_draft_and_bumps_layout_rev() {
    let (mut e, c) = engine();
    let mut layout = Layout {
        schema: 1,
        id: "user.custom".into(),
        name: "Custom".into(),
        canvas: Default::default(),
        components: vec![],
        extra: Default::default(),
    };
    e.apply(
        Command::UpsertLayout {
            layout: layout.clone(),
        },
        c.now(),
    );
    let before = e.snapshot(c.now(), 0).layout_rev;

    layout.name = "Custom v2".into();
    e.apply(
        Command::UpsertLayout {
            layout: layout.clone(),
        },
        c.now(),
    );

    let ev = e.apply(
        Command::PublishLayout {
            id: "user.custom".into(),
        },
        c.now(),
    );
    assert!(ev.contains(&Event::LayoutsChanged));
    assert_eq!(e.snapshot(c.now(), 0).layout_rev, before + 1);
    assert!(e.project().layout_drafts.is_empty());
    assert_eq!(e.project().layouts.len(), 1);
    assert_eq!(e.project().layouts[0].name, "Custom v2");
    assert!(e
        .project()
        .all_layouts()
        .iter()
        .any(|l| l.id == "user.custom" && l.name == "Custom v2"));
}

#[test]
fn publish_layout_blocked_in_show_mode_draft_save_allowed() {
    let (mut e, c) = engine();
    let layout = Layout {
        schema: 1,
        id: "user.armed".into(),
        name: "Armed".into(),
        canvas: Default::default(),
        components: vec![],
        extra: Default::default(),
    };
    e.apply(
        Command::UpsertLayout {
            layout: layout.clone(),
        },
        c.now(),
    );
    e.apply(
        Command::PublishLayout {
            id: "user.armed".into(),
        },
        c.now(),
    );
    let published_rev = e.snapshot(c.now(), 0).layout_rev;

    e.apply(
        Command::SetShowMode {
            mode: ShowMode::Show,
        },
        c.now(),
    );

    // Draft edits remain allowed while armed (prep next look offline).
    let mut next = layout.clone();
    next.name = "Armed next".into();
    let ev = e.apply(Command::UpsertLayout { layout: next }, c.now());
    assert!(
        ev.iter()
            .all(|e| !matches!(e, Event::CommandRejected { .. })),
        "draft save must be allowed in Show Mode"
    );
    assert_eq!(e.snapshot(c.now(), 0).layout_rev, published_rev);
    assert_eq!(e.project().layouts[0].name, "Armed");
    assert_eq!(e.project().layout_drafts[0].name, "Armed next");

    // Publishing while armed is rejected — live stage stays on published.
    let ev = e.apply(
        Command::PublishLayout {
            id: "user.armed".into(),
        },
        c.now(),
    );
    assert!(matches!(&ev[0], Event::CommandRejected { .. }));
    assert_eq!(e.snapshot(c.now(), 0).layout_rev, published_rev);
    assert_eq!(e.project().layouts[0].name, "Armed");
}

#[test]
fn discard_layout_draft_keeps_published() {
    let (mut e, c) = engine();
    let layout = Layout {
        schema: 1,
        id: "user.keep".into(),
        name: "Keep".into(),
        canvas: Default::default(),
        components: vec![],
        extra: Default::default(),
    };
    e.apply(
        Command::UpsertLayout {
            layout: layout.clone(),
        },
        c.now(),
    );
    e.apply(
        Command::PublishLayout {
            id: "user.keep".into(),
        },
        c.now(),
    );
    let mut dirty = layout.clone();
    dirty.name = "Dirty".into();
    e.apply(Command::UpsertLayout { layout: dirty }, c.now());
    assert!(e.project().has_unpublished_draft("user.keep"));

    let rev = e.snapshot(c.now(), 0).layout_rev;
    let ev = e.apply(
        Command::DiscardLayoutDraft {
            id: "user.keep".into(),
        },
        c.now(),
    );
    assert!(ev.contains(&Event::LayoutDraftChanged));
    assert!(!e.project().has_unpublished_draft("user.keep"));
    assert_eq!(e.project().layouts[0].name, "Keep");
    assert_eq!(e.snapshot(c.now(), 0).layout_rev, rev);
}

#[test]
fn message_preset_resolves_from_settings() {
    let (mut e, c) = engine();
    // Default presets ship with the project; preset 1 = "PLEASE WRAP UP".
    e.apply(Command::MessagePreset { n: 1 }, c.now());
    let snap = e.snapshot(c.now(), 0);
    let msg = snap.message.expect("preset set a message");
    assert_eq!(msg.text, "PLEASE WRAP UP");
    assert!(msg.flash);
    // Unknown preset: no-op.
    e.apply(Command::MessagePreset { n: 42 }, c.now());
    assert!(
        e.snapshot(c.now(), 0).message.is_some(),
        "no-op leaves message"
    );
}

#[test]
fn builtin_layouts_parse_and_reference_theme_tokens() {
    let layouts = Layout::builtins();
    assert_eq!(layouts.len(), 5);
    let theme = Theme::default();
    for layout in &layouts {
        assert!(!layout.components.is_empty());
        for comp in &layout.components {
            for c in [&comp.style.color, &comp.style.background]
                .into_iter()
                .flatten()
            {
                if let Some(token) = c.strip_prefix('$') {
                    assert!(
                        token == "timer.auto" || theme.colors.contains_key(token),
                        "layout {} references unknown color token {c}",
                        layout.id
                    );
                }
            }
            if let Some(f) = &comp.style.font_family {
                if let Some(token) = f.strip_prefix('$') {
                    assert!(
                        theme.fonts.contains_key(token),
                        "layout {} references unknown font token {f}",
                        layout.id
                    );
                }
            }
        }
    }
}

#[test]
fn revision_counters_signal_freshness_exactly() {
    let (mut e, clock) = engine();
    let base = e.snapshot(clock.now(), 0);

    // Runtime commands move NEITHER rev: no spurious refetches at 10 Hz.
    e.apply(Command::StartTimer, clock.now());
    e.apply(Command::AdjustTimer { delta_ms: 60_000 }, clock.now());
    e.apply(Command::NextCue, clock.now());
    let snap = e.snapshot(clock.now(), 1);
    assert_eq!(snap.rundown_rev, base.rundown_rev);
    assert_eq!(snap.doc_rev, base.doc_rev);

    // A rundown edit bumps both.
    let seg = e.project().rundown.segments[0].clone();
    e.apply(
        Command::UpsertSegment {
            segment: Segment {
                title: "Renamed".into(),
                ..seg
            },
            at: None,
        },
        clock.now(),
    );
    let snap2 = e.snapshot(clock.now(), 2);
    assert_eq!(snap2.rundown_rev, snap.rundown_rev + 1);
    assert_eq!(snap2.doc_rev, snap.doc_rev + 1);

    // A settings change (no events emitted) still bumps doc_rev — panels
    // must learn about it without polling — but not rundown_rev.
    e.apply(Command::SetAutoStart { on: true }, clock.now());
    let snap3 = e.snapshot(clock.now(), 3);
    assert_eq!(snap3.rundown_rev, snap2.rundown_rev);
    assert_eq!(snap3.doc_rev, snap2.doc_rev + 1);

    // Show Mode rejections leave both untouched (state unchanged).
    e.apply(
        Command::SetShowMode {
            mode: ShowMode::Show,
        },
        clock.now(),
    );
    let before = e.snapshot(clock.now(), 4);
    let events = e.apply(
        Command::SetRundown {
            rundown: Rundown::default(),
        },
        clock.now(),
    );
    assert!(matches!(events[0], Event::CommandRejected { .. }));
    let after = e.snapshot(clock.now(), 5);
    assert_eq!(after.rundown_rev, before.rundown_rev);
    assert_eq!(after.doc_rev, before.doc_rev);
}

// ---- Time-of-day rundowns (issue #10) ----------------------------------
//
// Ballroom rundowns are wall-clock documents. These lock in what "behind
// schedule" means once segments carry a scheduled start.

/// Local time of day in ms, measured from midnight on the show day — what
/// the app computes from the local calendar and hands to `snapshot_at`.
/// Hours past 24 are legal and mean "the small hours of the next morning".
fn tod(h: i64, m: i64) -> Option<i64> {
    Some((h * 60 + m) * 60_000)
}

fn scheduled_project() -> Project {
    let mut p = Project::default();
    p.settings.schedule_policy = SchedulePolicy::FixedSchedule;
    p.rundown.segments = vec![
        Segment::new("Opening", secs(600)).at(TimeOfDay::parse("09:00").unwrap()),
        Segment::new("Keynote", secs(1200)).at(TimeOfDay::parse("09:10").unwrap()),
        // Lunch is a hard anchor: it starts at noon whatever came before.
        Segment::new("Lunch", secs(3600))
            .at(TimeOfDay::parse("12:00").unwrap())
            .anchored(),
    ];
    p
}

#[test]
fn time_of_day_parses_and_formats() {
    assert_eq!(TimeOfDay::parse("09:15").unwrap().minutes(), 555);
    assert_eq!(TimeOfDay::parse(" 9:05 ").unwrap().minutes(), 545);
    assert_eq!(TimeOfDay::parse("09:15").unwrap().format(), "09:15");
    // Past midnight stays ordered but displays on a 24-hour clock.
    assert_eq!(TimeOfDay::parse("26:30").unwrap().format(), "02:30");
    // Colon-less show-document form.
    assert_eq!(TimeOfDay::parse("0915").unwrap().minutes(), 555);
    assert_eq!(TimeOfDay::parse("915").unwrap().minutes(), 555);
    assert!(TimeOfDay::parse("09:60").is_none());
    assert!(TimeOfDay::parse("nope").is_none());
    assert!(TimeOfDay::parse("48:00").is_none());
    // Minutes are always two digits — "9:1" is ambiguous, not 09:01.
    assert!(TimeOfDay::parse("9:1").is_none());
    assert!(TimeOfDay::parse("9").is_none());
    // Internal whitespace is rejected here exactly as the UI parser rejects
    // it: a cell must never mean one thing in Rust and another in the editor.
    for ambiguous in ["9 :15", "9: 15", "9 15", "0 915"] {
        assert!(TimeOfDay::parse(ambiguous).is_none(), "{ambiguous:?}");
    }
    // Multi-byte input must not panic on the colon-less path.
    assert!(TimeOfDay::parse("9é5").is_none());
    assert!(TimeOfDay::parse("naïve").is_none());
}

#[test]
fn a_show_running_past_midnight_keeps_counting_up() {
    // 02:30 on a show that started yesterday morning is 26:30 on ITS day,
    // which is how the rundown writes it. The app measures the time of day
    // from the show day's midnight for exactly this reason; if it snapped
    // back to zero at midnight the show would read as 22 hours early.
    let mut p = Project::default();
    p.settings.schedule_policy = SchedulePolicy::FixedSchedule;
    p.rundown.segments =
        vec![Segment::new("Last set", secs(1800)).at(TimeOfDay::parse("26:00").unwrap())];
    let mut e = Engine::new(p);
    let c = Clock::new();
    e.apply(Command::StartTimer, c.now());

    // 02:20 the next morning = 26:20; due to end at 26:30, so ten early.
    assert_eq!(e.snapshot_at(c.now(), 0, tod(26, 20)).diff_ms, -10 * 60_000);
    // 02:45 = 26:45: fifteen behind.
    assert_eq!(e.snapshot_at(c.now(), 0, tod(26, 45)).diff_ms, 15 * 60_000);
}

#[test]
fn a_snapshot_with_no_time_of_day_uses_the_duration_chain() {
    // The plain `snapshot` is the no-clock path: callers that cannot supply
    // a local time of day (tests, the LAN server's own snapshots) must get
    // the old answer, never a UTC-flavoured guess at one.
    let mut e = Engine::new(scheduled_project());
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(900)); // 300s over the 600s Opening
    assert_eq!(e.snapshot(c.now(), 1_700_000_000_000).diff_ms, 300_000);
    assert_eq!(e.snapshot(c.now(), 0).diff_ms, e.diff_ms(c.now()));
}

#[test]
fn an_anchor_without_a_scheduled_start_does_not_move_the_baseline() {
    // Every entry path refuses this combination, but a hand-edited or
    // externally generated project file can still carry it. It must not
    // silently forgive an overrun.
    let mut p = Project::default();
    p.settings.schedule_policy = SchedulePolicy::FixedSchedule;
    let mut loose = Segment::new("Floater", secs(600));
    loose.anchor = true; // no scheduled_start
    p.rundown.segments = vec![Segment::new("Opening", secs(600)), loose];
    let mut e = Engine::new(p);
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(1200)); // Opening ran 10 min long
    e.apply(Command::NextCue, c.now());

    // The 10 minutes of overrun are still on the books.
    assert_eq!(e.diff_ms(c.now()), 600_000);
}

#[test]
fn fixed_schedule_measures_against_the_clock() {
    let mut e = Engine::new(scheduled_project());
    let c = Clock::new();
    e.apply(Command::StartTimer, c.now()); // enters Opening (09:00, 10 min)

    // 09:08 — due to end at 09:10, so we are two minutes AHEAD.
    let snap = e.snapshot_at(c.now(), 0, tod(9, 8));
    assert_eq!(snap.diff_ms, -2 * 60_000);

    // 09:17 — seven minutes past the 09:10 due end: behind.
    let snap = e.snapshot_at(c.now(), 0, tod(9, 17));
    assert_eq!(snap.diff_ms, 7 * 60_000);

    // The cue carries its schedule so displays can show it.
    let cue = snap.cue.current.unwrap();
    assert_eq!(cue.scheduled_start_ms, Some(9 * 3_600_000));
    assert!(!cue.anchor);
}

#[test]
fn entering_a_hard_anchor_puts_the_show_back_on_schedule() {
    let mut e = Engine::new(scheduled_project());
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(1800)); // Opening ran 30 min against a 10 min plan
    e.apply(Command::NextCue, c.now()); // Keynote
    c.advance(secs(1800));
    e.apply(Command::NextCue, c.now()); // Lunch — the hard anchor

    // At exactly noon, standing in the anchored segment, the show is on
    // schedule by definition however badly the morning ran.
    let snap = e.snapshot_at(c.now(), 0, tod(12, 0));
    assert_eq!(snap.diff_ms, -(3600 * 1000), "due to end at 13:00");
    let cue = snap.cue.current.unwrap();
    assert!(cue.anchor);

    // History is preserved — the anchor moves the baseline, never the facts.
    assert_eq!(e.ledger().len(), 3);
    assert!(e
        .ledger()
        .iter()
        .any(|r| r.title == "Opening" && r.actual == secs(1800)));
}

#[test]
fn duration_only_rundowns_are_unaffected_by_the_clock_path() {
    // No scheduled starts: the diff must stay exactly the duration-chain
    // result regardless of what wall clock is supplied.
    let (mut e, mut c) = engine();
    e.apply(
        Command::SetSchedulePolicy {
            policy: SchedulePolicy::FixedSchedule,
        },
        c.now(),
    );
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700)); // 100s over a 600s plan
    let by_clock = e.snapshot_at(c.now(), 0, tod(14, 37)).diff_ms;
    let by_chain = e.diff_ms(c.now());
    assert_eq!(by_clock, by_chain);
    assert_eq!(by_clock, 100_000);
}

#[test]
fn flexible_policy_ignores_scheduled_starts() {
    // Flexible rundown means "run in order, times are guidance" — the clock
    // path must not engage even when the segments carry start times.
    let mut project = scheduled_project();
    project.settings.schedule_policy = SchedulePolicy::FlexibleRundown;
    let mut e = Engine::new(project);
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(700));
    let snap = e.snapshot_at(c.now(), 0, tod(23, 45));
    assert_eq!(snap.diff_ms, 100_000, "duration chain, not the clock");
}

// ---- Anchor baseline lifetime -------------------------------------------
//
// The baseline is an index into the ledger, so it is only meaningful for the
// ledger it was taken from: it must reset with it and travel with it.

/// Runs `scheduled_project` up to the hard anchor, leaving a non-zero
/// baseline behind.
fn engine_past_an_anchor() -> (Engine, Clock) {
    let mut e = Engine::new(scheduled_project());
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(1800));
    e.apply(Command::NextCue, c.now());
    c.advance(secs(1800));
    e.apply(Command::NextCue, c.now()); // Lunch — the hard anchor
    (e, c)
}

#[test]
fn a_new_show_plan_does_not_inherit_the_old_anchor_baseline() {
    let overrun_first_segment = |e: &mut Engine, c: &mut Clock| {
        e.apply(Command::StartTimer, c.now());
        c.advance(secs(700)); // 100s over the 600s plan
        e.diff_ms(c.now())
    };

    let (mut e, mut c) = engine_past_an_anchor();
    e.apply(
        Command::LoadProject {
            project: project_3seg(),
        },
        c.now(),
    );
    assert_eq!(overrun_first_segment(&mut e, &mut c), 100_000, "load");

    let (mut e, mut c) = engine_past_an_anchor();
    e.apply(
        Command::SetRundown {
            rundown: project_3seg().rundown,
        },
        c.now(),
    );
    assert_eq!(overrun_first_segment(&mut e, &mut c), 100_000, "import");
}

#[test]
fn segments_before_an_anchor_are_not_charged_after_it() {
    // Everything before a hard anchor was closed out on entry. An untimed
    // segment following it falls back to the duration chain, which must not
    // mistake those closed-out segments for jumped-over ones.
    let mut p = scheduled_project();
    p.rundown.segments.push(Segment::new("Q&A", secs(600)));
    let mut e = Engine::new(p);
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(600));
    e.apply(Command::NextCue, c.now());
    c.advance(secs(1200));
    e.apply(Command::NextCue, c.now()); // Lunch — the hard anchor
    c.advance(secs(3600));
    e.apply(Command::NextCue, c.now()); // Q&A, untimed

    // Every segment ran exactly to plan.
    assert_eq!(e.snapshot_at(c.now(), 0, tod(13, 0)).diff_ms, 0);
}

#[test]
fn crash_recovery_keeps_the_anchor_baseline() {
    let mut p = scheduled_project();
    p.settings.schedule_policy = SchedulePolicy::FlexibleRundown;
    let mut e = Engine::new(p.clone());
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(1800)); // 20 min over
    e.apply(Command::NextCue, c.now());
    c.advance(secs(1200));
    e.apply(Command::NextCue, c.now()); // Lunch — back on schedule
    assert_eq!(e.diff_ms(c.now()), 0);

    // Through JSON, as the checkpoint is.
    let checkpoint = serde_json::to_value(e.export_runtime(c.now(), 0)).unwrap();
    // Builds from before 0.2.0 did not record the baseline.
    let mut older = checkpoint.clone();
    older.as_object_mut().unwrap().remove("anchor_baseline");
    for checkpoint in [checkpoint, older] {
        let mut restored = Engine::new(p.clone());
        restored.restore_runtime(
            &serde_json::from_value(checkpoint.clone()).unwrap(),
            Duration::ZERO,
        );
        assert_eq!(restored.diff_ms(c.now()), 0, "{checkpoint}");
    }
}

#[test]
fn time_up_counts_once_per_run_out() {
    let (mut e, mut c) = engine();
    let time_up = |events: Vec<Event>| events.contains(&Event::TimeUp);
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(599));
    assert!(!time_up(e.tick(c.now())));
    c.advance(secs(1));
    assert!(time_up(e.tick(c.now())));
    c.advance(secs(1));
    assert!(!time_up(e.tick(c.now())));
    assert_eq!(e.snapshot(c.now(), 0).time_up_seq, 1);

    // One more minute for the speaker earns one more ring.
    e.apply(Command::AdjustTimer { delta_ms: 60_000 }, c.now());
    c.advance(secs(60));
    assert!(time_up(e.tick(c.now())));

    // Taking away more time than is left rings straight away.
    e.apply(Command::NextCue, c.now());
    let ev = e.apply(
        Command::AdjustTimer {
            delta_ms: -1_200_000,
        },
        c.now(),
    );
    assert!(time_up(ev));
    assert_eq!(e.snapshot(c.now(), 0).time_up_seq, 3);
}

#[test]
fn moving_to_a_zero_length_segment_does_not_ring() {
    let mut p = project_3seg();
    p.rundown.segments[1].planned = Duration::ZERO;
    let mut e = Engine::new(p);
    let mut c = Clock::new();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(5));
    e.tick(c.now());
    let ev = e.apply(Command::NextCue, c.now());
    assert!(!ev.contains(&Event::TimeUp));
    c.advance(secs(5));
    assert!(!e.tick(c.now()).contains(&Event::TimeUp));
}

#[test]
fn a_recovered_overtime_segment_does_not_ring() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(601));
    e.tick(c.now());
    let saved = e.export_runtime(c.now(), 0);

    let mut back = Engine::new(e.project().clone());
    back.restore_runtime(&saved, Duration::ZERO);
    back.tick(c.now());
    let ev = back.apply(Command::StartTimer, c.now());
    assert!(!ev.contains(&Event::TimeUp));
    c.advance(secs(1));
    assert!(!back.tick(c.now()).contains(&Event::TimeUp));
}

#[test]
fn the_bell_can_be_silenced_while_show_mode_is_armed() {
    let (mut e, c) = engine();
    e.apply(Command::SetTimeUpBell { on: true }, c.now());
    let armed = Command::SetShowMode {
        mode: ShowMode::Show,
    };
    e.apply(armed, c.now());
    e.apply(Command::SetTimeUpBell { on: false }, c.now());
    assert!(!e.project().settings.time_up_bell);
}

#[test]
fn appending_segments_leaves_the_live_one_running() {
    let (mut e, mut c) = engine();
    e.apply(Command::StartTimer, c.now());
    c.advance(secs(5));
    let append = || Command::AppendSegments {
        segments: vec![Segment::new("Raffle", secs(60))],
    };
    e.apply(append(), c.now());
    let snap = e.snapshot(c.now(), 0);
    assert_eq!((snap.cue.index, snap.cue.total), (Some(0), 4));
    assert_eq!(snap.timer.elapsed_ms, 5_000);
    assert_eq!(snap.rundown_rev, 1);

    let armed = Command::SetShowMode {
        mode: ShowMode::Show,
    };
    e.apply(armed, c.now());
    let ev = e.apply(append(), c.now());
    assert!(matches!(ev[0], Event::CommandRejected { .. }));
}
