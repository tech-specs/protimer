//! Getting back on time, through the engine: what is suggested, what it wins,
//! who may do it, and that nothing about it touches a live clock.

use hardout_core::*;
use proptest::prelude::*;
use std::time::{Duration, Instant};
use uuid::Uuid;

const MIN: i64 = 60_000;

fn mins(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}
fn tod(h: u32, m: u32) -> TimeOfDay {
    TimeOfDay::from_minutes(h * 60 + m)
}
fn at(h: i64, m: i64) -> i64 {
    (h * 60 + m) * MIN
}

struct Show {
    e: Engine,
    now: Instant,
    /// Time of day; `None` for a machine without a schedule to compare with.
    tod: Option<i64>,
}

impl Show {
    /// 10:00 Opening 45 (live), Panel 40, Demo 20, Q&A 15, Lunch 60 at 12:00,
    /// Close 30.
    fn conference() -> Self {
        Self::new(vec![
            Segment::new("Opening", mins(45)).at(tod(10, 0)),
            Segment::new("Panel", mins(40)),
            Segment::new("Demo", mins(20)),
            Segment::new("Q&A", mins(15)),
            Segment::new("Lunch", mins(60)).at(tod(12, 0)).anchored(),
            Segment::new("Close", mins(30)),
        ])
    }

    fn new(segments: Vec<Segment>) -> Self {
        let mut project = Project::default();
        project.rundown.segments = segments;
        Self {
            e: Engine::new(project),
            now: Instant::now(),
            tod: None,
        }
    }

    /// Go live with the first segment at this time of day.
    fn start(mut self, tod: i64) -> Self {
        self.tod = Some(tod);
        self.ok(Command::StartTimer);
        self
    }

    fn pass(&mut self, minutes: u64) {
        self.now += mins(minutes);
        self.tod = self.tod.map(|t| t + minutes as i64 * MIN);
    }

    fn apply(&mut self, cmd: Command) -> Vec<Event> {
        self.e.apply(cmd, self.now)
    }

    fn ok(&mut self, cmd: Command) {
        let events = self.apply(cmd);
        assert_eq!(rejection(&events), None);
    }

    fn view(&self) -> RecoveryView {
        self.e.recovery(self.now, self.tod)
    }

    fn option(&self, kind: OptionKind) -> RecoveryOption {
        let view = self.view();
        let found = view.options.iter().find(|o| o.kind == kind).cloned();
        found.unwrap_or_else(|| panic!("no {kind:?} in {view:#?}"))
    }

    fn take(&mut self, kind: OptionKind) {
        let cuts = self.option(kind).cuts;
        let stamp = self.view().stamp;
        self.ok(Command::ApplyRecovery { stamp, cuts });
    }

    fn cut(&self, title: &str, minutes: u64) -> Cut {
        Cut {
            id: self.seg(title).id,
            planned: mins(minutes),
            dropped: minutes == 0,
        }
    }

    fn seg(&self, title: &str) -> &Segment {
        let segments = &self.e.project().rundown.segments;
        segments.iter().find(|s| s.title == title).unwrap()
    }

    /// Length in minutes per segment, 0 when dropped.
    fn lengths(&self) -> Vec<u64> {
        let segments = &self.e.project().rundown.segments;
        segments
            .iter()
            .map(|s| {
                if s.dropped {
                    0
                } else {
                    s.planned.as_secs() / 60
                }
            })
            .collect()
    }

    fn crew(&self) -> CrewView {
        self.e.crew_view(self.now, self.tod)
    }

    fn live_title(&mut self) -> String {
        let snapshot = self.e.snapshot(self.now, 0);
        snapshot.cue.current.map(|c| c.title).unwrap_or_default()
    }
}

fn rejection(events: &[Event]) -> Option<&str> {
    events.iter().find_map(|e| match e {
        Event::CommandRejected { reason } => Some(reason.as_str()),
        _ => None,
    })
}

fn over(goals: &[Goal]) -> Vec<(&str, i64)> {
    goals
        .iter()
        .map(|g| (g.title.as_str(), g.over_ms / MIN))
        .collect()
}

#[test]
fn nothing_is_suggested_while_the_show_is_on_time() {
    let mut s = Show::conference();
    s.tod = Some(at(9, 0));
    assert!(s.view().goals.is_empty(), "before the show");
    let s = s.start(at(10, 0));
    let view = s.view();
    assert!(view.goals.is_empty() && view.options.is_empty() && view.items.is_empty());
}

#[test]
fn twelve_minutes_late_for_lunch() {
    let s = Show::conference().start(at(10, 12));
    let view = s.view();
    assert_eq!(over(&view.goals), [("Lunch", 12)]);
    assert_eq!(view.goals[0].at_ms, Some(at(12, 0)));

    let made = |kind| {
        let option = s.option(kind);
        let cuts: Vec<_> = option
            .cuts
            .iter()
            .map(|c| {
                let title = s.e.project().rundown.segments.iter().find(|x| x.id == c.id);
                (
                    title.unwrap().title.as_str(),
                    c.planned.as_secs() / 60,
                    c.dropped,
                )
            })
            .collect();
        (cuts, option.goals[0].over_ms / MIN)
    };
    assert_eq!(
        made(OptionKind::TrimEvenly),
        (
            vec![
                ("Panel", 34, false),
                ("Demo", 17, false),
                ("Q&A", 12, false)
            ],
            0
        )
    );
    assert_eq!(
        made(OptionKind::FewestChanges),
        (vec![("Panel", 28, false)], 0)
    );
    assert_eq!(made(OptionKind::DropOne), (vec![("Q&A", 15, true)], -3));
}

#[test]
fn a_clock_that_is_slightly_off_does_not_cost_a_minute() {
    for off in [-40, 40, 29_000] {
        let s = Show::conference().start(at(10, 12) + off);
        let cut: Duration = s
            .option(OptionKind::TrimEvenly)
            .cuts
            .iter()
            .map(|c| {
                let i = s.e.project().rundown.index_of(c.id).unwrap();
                s.e.project().rundown.segments[i].planned - c.planned
            })
            .sum();
        assert_eq!(cut, mins(12), "{off} ms");
    }
}

#[test]
fn cutting_wins_the_time_back_on_every_screen() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::FewestChanges);
    assert_eq!(s.lengths(), [45, 28, 20, 15, 60, 30]);
    assert!(s.view().goals.is_empty());

    let crew = s.crew();
    assert_eq!(crew.items[4].cut_needed_ms, 0);
    // The plan itself has not moved: Panel is still 12 minutes late to start.
    assert_eq!(crew.late_ms, Some(12 * MIN));
    assert_eq!(
        (crew.items[1].planned_ms, crew.items[1].original_ms),
        (28 * 60_000, 40 * 60_000)
    );
    s.pass(45);
    s.ok(Command::NextCue);
    s.pass(28);
    s.ok(Command::NextCue);
    // 11:25, exactly when Demo was meant to start.
    assert_eq!(s.crew().items[2].planned_start_ms, s.tod);
    assert_eq!(s.crew().late_ms, Some(0));
}

#[test]
fn without_scheduled_times_the_running_difference_counts() {
    let plain = ["A", "B", "C"].map(|t| Segment::new(t, mins(30))).to_vec();
    let mut s = Show::new(plain).start(at(10, 0));
    assert!(s.view().goals.is_empty());
    // Ten more minutes for A are known to be missing before they are used up.
    s.ok(Command::AdjustTimer { delta_ms: 10 * MIN });
    assert_eq!(over(&s.view().goals), [("", 10)]);
    assert_eq!(s.view().goals[0].anchor, None);

    s.take(OptionKind::TrimEvenly);
    assert_eq!(s.lengths(), [30, 25, 25]);
    assert!(s.view().goals.is_empty(), "not asked for twice");

    // Each item that was cut takes five minutes off once it is over.
    for (minutes, late) in [(40, 10), (25, 5)] {
        s.pass(minutes);
        s.ok(Command::NextCue);
        assert_eq!(s.e.diff_ms(s.now), late * MIN);
        assert!(s.view().goals.is_empty());
    }
    s.pass(25);
    assert!(s.view().goals.is_empty(), "ends on time");
}

#[test]
fn a_dropped_segment_is_time_won_once_it_is_passed() {
    let plain = ["A", "B", "C"].map(|t| Segment::new(t, mins(30))).to_vec();
    for policy in [
        SchedulePolicy::FlexibleRundown,
        SchedulePolicy::FixedSchedule,
    ] {
        let mut s = Show::new(plain.clone()).start(at(10, 0));
        s.ok(Command::SetSchedulePolicy { policy });
        s.pass(50);
        let (stamp, cuts) = (s.view().stamp, vec![s.cut("B", 0)]);
        s.ok(Command::ApplyRecovery { stamp, cuts });
        assert_eq!(s.e.diff_ms(s.now), 20 * MIN, "{policy:?}");
        s.ok(Command::NextCue);
        assert_eq!(s.live_title(), "C");
        assert_eq!(s.e.diff_ms(s.now), -10 * MIN, "{policy:?}");
    }
}

#[test]
fn next_and_prev_pass_over_a_dropped_segment_and_jumping_brings_it_back() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::DropOne);
    let snapshot = s.e.snapshot(s.now, 0);
    assert_eq!(snapshot.cue.next.unwrap().title, "Panel");
    s.ok(Command::NextCue);
    s.ok(Command::NextCue);
    assert_eq!(s.live_title(), "Demo");
    assert_eq!(
        s.e.snapshot(s.now, 0).cue.next.unwrap().title,
        "Lunch",
        "displays skip it too"
    );
    s.ok(Command::NextCue);
    assert_eq!(s.live_title(), "Lunch");
    s.ok(Command::PrevCue);
    assert_eq!(s.live_title(), "Demo");

    let (doc, stamp) = (s.e.doc_rev(), s.view().stamp);
    s.ok(Command::JumpToIndex { index: 3 });
    assert_eq!(s.live_title(), "Q&A");
    assert!(!s.seg("Q&A").dropped);
    assert_ne!(s.e.doc_rev(), doc, "or autosave would not store it");
    assert_ne!(s.view().stamp, stamp);
    let doc = s.e.doc_rev();
    s.ok(Command::JumpToIndex { index: 1 });
    assert_eq!(s.e.doc_rev(), doc, "a plain jump changes no document");
}

#[test]
fn a_dropped_opener_is_not_where_the_show_starts() {
    let mut s = Show::new(vec![
        Segment::new("Doors", mins(10)),
        Segment::new("Welcome", mins(10)),
    ]);
    let (stamp, cuts) = (s.view().stamp, vec![s.cut("Doors", 0)]);
    s.ok(Command::ApplyRecovery { stamp, cuts });
    s.ok(Command::StartTimer);
    assert_eq!(s.live_title(), "Welcome");
}

#[test]
fn cutting_before_a_gap_only_helps_as_far_as_the_gap() {
    // Demo waits for 11:00 however short Panel gets, so only Demo can give
    // Lunch the ten minutes it lacks.
    let mut s = Show::new(vec![
        Segment::new("Opening", mins(30)).at(tod(10, 0)),
        Segment::new("Panel", mins(20)),
        Segment::new("Demo", mins(40)).at(tod(11, 0)),
        Segment::new("Lunch", mins(60)).at(tod(11, 30)).anchored(),
    ])
    .start(at(10, 0));
    assert_eq!(over(&s.view().goals), [("Lunch", 10)]);
    for option in s.view().options {
        assert_eq!(over(&option.goals)[0].1.max(0), 0, "{option:#?}");
        assert!(option.cuts.iter().all(|c| c.id == s.seg("Demo").id));
    }

    // Fifteen minutes later Demo is 5 late: Panel can win those 5, no more.
    s.ok(Command::AdjustTimer { delta_ms: 15 * MIN });
    assert_eq!(over(&s.view().goals), [("Lunch", 15)]);
    let trim = s.option(OptionKind::TrimEvenly);
    assert_eq!(over(&trim.goals), [("Lunch", 0)]);
    let by_hand = vec![s.cut("Panel", 5)];
    let goals = s.e.recovery_outcome(&by_hand, s.now, s.tod).unwrap();
    assert_eq!(over(&goals), [("Lunch", 10)], "15 cut, 5 won");
}

#[test]
fn each_anchor_is_met_by_the_items_before_it() {
    let s = Show::new(vec![
        Segment::new("Opening", mins(30)).at(tod(10, 0)),
        Segment::new("Panel", mins(40)),
        Segment::new("Lunch", mins(50)).at(tod(11, 0)).anchored(),
        Segment::new("Awards", mins(30)),
        Segment::new("Satellite", mins(10))
            .at(tod(12, 10))
            .anchored(),
    ])
    .start(at(10, 0));
    assert_eq!(over(&s.view().goals), [("Lunch", 10), ("Satellite", 10)]);
    for option in s.view().options {
        assert!(option.goals.iter().all(|g| g.over_ms <= 0), "{option:#?}");
        assert!(option.cuts.iter().any(|c| c.id == s.seg("Panel").id));
    }
    // An anchor may run shorter, but it is never dropped.
    let items = s.view().items;
    let lunch = items.iter().find(|i| i.title == "Lunch").unwrap();
    assert!(!lunch.can_drop);
    assert!(items
        .iter()
        .any(|i| i.title == "Awards" && i.can_drop && i.planned_ms == 30 * 60_000));
}

#[test]
fn protected_and_short_items_are_left_alone() {
    let mut segments = Show::conference().e.project().rundown.segments.clone();
    segments[1].protected = true;
    segments[2].planned = mins(5);
    segments[3].planned = mins(7);
    let s = Show::new(segments).start(at(10, 45));
    assert_eq!(over(&s.view().goals), [("Lunch", 22)]);
    let trim = s.option(OptionKind::TrimEvenly);
    assert_eq!(trim.cuts, [s.cut("Q&A", 5)]);
    assert_eq!(over(&trim.goals), [("Lunch", 20)], "says what is missing");
    assert_eq!(
        s.view().options.len(),
        1,
        "no duplicate, nothing big enough"
    );

    let mut segments = s.e.project().rundown.segments.clone();
    segments.iter_mut().for_each(|s| s.protected = true);
    let s = Show::new(segments).start(at(10, 45));
    let view = s.view();
    assert_eq!(over(&view.goals), [("Lunch", 22)]);
    assert!(view.options.is_empty() && view.items.is_empty());
}

#[test]
fn a_mistyped_length_does_not_stall_the_clock() {
    let years = Duration::from_secs(u32::MAX as u64);
    let s = Show::new(vec![
        Segment::new("Opening", mins(30)).at(tod(10, 0)),
        Segment::new("Typo", years),
        Segment::new("Lunch", mins(60)).at(tod(12, 0)).anchored(),
    ])
    .start(at(10, 0));
    let began = Instant::now();
    assert!(!s.view().options.is_empty());
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[test]
fn only_what_may_be_cut_is_cut_and_all_or_nothing() {
    let mut s = Show::conference().start(at(10, 12));
    let mut protected = s.seg("Demo").clone();
    protected.protected = true;
    s.ok(Command::UpsertSegment {
        segment: protected,
        at: None,
    });
    let good = s.cut("Panel", 30);
    let gone = Cut {
        id: SegmentId::new(),
        ..good
    };
    for (bad, why) in [
        (s.cut("Opening", 20), "already started"),
        (s.cut("Demo", 10), "protected"),
        (s.cut("Lunch", 0), "fixed start"),
        (s.cut("Q&A", 16), "shorter"),
        (s.cut("Q&A", 15), "shorter"),
        (good, "once"),
        (gone, "no longer in the rundown"),
    ] {
        let stamp = s.view().stamp;
        let events = s.apply(Command::ApplyRecovery {
            stamp,
            cuts: vec![good, bad],
        });
        let reason = rejection(&events).unwrap_or_else(|| panic!("allowed: {why}"));
        assert!(reason.contains(why), "{reason:?} should mention {why:?}");
        assert_eq!(s.lengths(), [45, 40, 20, 15, 60, 30], "{why}");
    }
    let stamp = s.view().stamp;
    let events = s.apply(Command::ApplyRecovery {
        stamp,
        cuts: vec![],
    });
    assert!(rejection(&events).is_some());
}

#[test]
fn options_from_before_the_show_moved_on_are_refused() {
    let mut s = Show::conference().start(at(10, 12));
    let (stamp, cuts) = (s.view().stamp, s.option(OptionKind::DropOne).cuts);
    s.pass(1);
    s.ok(Command::PauseTimer);
    assert_eq!(s.view().stamp, stamp, "only the clock moved");
    s.ok(Command::NextCue);
    for stamp in [stamp, Uuid::nil()] {
        let events = s.apply(Command::ApplyRecovery {
            stamp,
            cuts: cuts.clone(),
        });
        assert!(rejection(&events).unwrap().contains("moved on"));
    }
}

#[test]
fn show_mode_allows_it() {
    let mut s = Show::conference().start(at(10, 12));
    s.ok(Command::SetShowMode {
        mode: ShowMode::Show,
    });
    let plan = [45, 40, 20, 15, 60, 30];
    s.take(OptionKind::TrimEvenly);
    assert_eq!(s.lengths(), [45, 34, 17, 12, 60, 30]);
    s.ok(Command::UndoRecovery);
    assert_eq!(s.lengths(), plan);
    s.take(OptionKind::DropOne);
    assert_eq!(s.lengths(), [45, 40, 20, 0, 60, 30]);
    s.ok(Command::RestoreOriginals);
    assert_eq!(s.lengths(), plan);
}

#[test]
fn dropping_the_last_segment_ends_the_show_earlier() {
    let mut s = Show::conference().start(at(10, 12));
    let before = s.crew();
    let (stamp, cuts) = (s.view().stamp, vec![s.cut("Close", 0)]);
    s.ok(Command::ApplyRecovery { stamp, cuts });
    let after = s.crew();
    let earlier = before.expected_end_ms.unwrap() - after.expected_end_ms.unwrap();
    assert_eq!(earlier, 30 * MIN);
    assert_eq!(after.planned_end_ms, before.planned_end_ms);
    assert_eq!(after.late_ms, before.late_ms, "nothing before it changed");
    assert_eq!(after.items[5].expected_start_ms, None);
}

#[test]
fn undo_puts_back_the_last_cuts_and_restore_puts_back_the_plan() {
    let mut s = Show::conference().start(at(10, 12));
    assert!(!s.view().can_undo && !s.view().can_restore);
    s.take(OptionKind::TrimEvenly);
    let (stamp, cuts) = (s.view().stamp, vec![s.cut("Panel", 20), s.cut("Demo", 0)]);
    s.ok(Command::ApplyRecovery { stamp, cuts });
    assert_eq!(s.lengths(), [45, 20, 0, 12, 60, 30]);

    s.ok(Command::UndoRecovery);
    assert_eq!(s.lengths(), [45, 34, 17, 12, 60, 30]);
    assert!(!s.view().can_undo, "one step");
    assert_eq!(s.seg("Panel").original_planned, Some(mins(40)));
    s.ok(Command::RestoreOriginals);
    assert_eq!(s.lengths(), [45, 40, 20, 15, 60, 30]);
    assert_eq!(s.seg("Panel").original_planned, None);
    assert!(!s.view().can_restore);
}

#[test]
fn undo_never_moves_a_live_clock() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::TrimEvenly);
    s.ok(Command::NextCue);
    let left = s.e.snapshot(s.now, 0).timer.remaining_ms;
    s.ok(Command::UndoRecovery);
    assert_eq!(s.e.snapshot(s.now, 0).timer.remaining_ms, left);
    assert_eq!(s.lengths(), [45, 34, 20, 15, 60, 30], "the rest is back");
}

#[test]
fn a_hand_edit_outlives_undo() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::TrimEvenly);
    let mut edited = s.seg("Demo").clone();
    edited.planned = mins(25);
    s.ok(Command::UpsertSegment {
        segment: edited,
        at: None,
    });
    s.ok(Command::UndoRecovery);
    assert_eq!(s.lengths(), [45, 40, 25, 15, 60, 30]);
}

#[test]
fn undo_survives_a_crash() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::TrimEvenly);
    let json = serde_json::to_string(&(s.e.project(), s.e.export_runtime(s.now, 0))).unwrap();
    let (project, runtime): (Project, _) = serde_json::from_str(&json).unwrap();
    let stale = s.view().stamp;
    s.e = Engine::new(project);
    s.e.restore_runtime(&runtime, Duration::ZERO);
    assert_ne!(s.view().stamp, stale);
    assert!(s.view().can_undo);
    s.ok(Command::UndoRecovery);
    assert_eq!(s.lengths(), [45, 40, 20, 15, 60, 30]);
}

#[test]
fn a_lead_asks_and_the_operator_answers() {
    let mut s = Show::conference().start(at(10, 12));
    let ask = |s: &Show, by: &str| Command::RequestRecovery {
        stamp: s.view().stamp,
        cuts: s.option(OptionKind::DropOne).cuts,
        by: by.into(),
    };
    let status = |s: &Show| s.view().request.map(|r| r.status);

    let cmd = ask(&s, "  Da\u{7}na ");
    s.ok(cmd);
    let request = s.view().request.unwrap();
    assert_eq!(request.by, "Dana");
    assert_eq!(request.items[0].title, "Q&A");
    assert_eq!(status(&s), Some(RequestStatus::Waiting));
    assert_eq!(s.lengths(), [45, 40, 20, 15, 60, 30], "nothing changes yet");

    // One at a time.
    let cmd = ask(&s, "Sam");
    let events = s.apply(cmd);
    assert!(rejection(&events).unwrap().contains("already waiting"));

    s.ok(Command::DeclineRecovery);
    assert_eq!(status(&s), Some(RequestStatus::Declined));

    // Accepting is applying what was asked.
    let cmd = ask(&s, "");
    s.ok(cmd);
    let request = s.view().request.unwrap();
    assert_eq!(request.by, "");
    let (stamp, cuts) = (s.view().stamp, request.cuts);
    s.ok(Command::ApplyRecovery { stamp, cuts });
    assert_eq!(status(&s), Some(RequestStatus::Accepted));
    assert_eq!(s.lengths(), [45, 40, 20, 0, 60, 30]);
}

#[test]
fn a_request_lapses_when_the_show_moves_on_or_something_else_is_chosen() {
    for (next, want) in [
        (true, RequestStatus::Lapsed),
        (false, RequestStatus::Declined),
    ] {
        let mut s = Show::conference().start(at(10, 12));
        let (stamp, cuts) = (s.view().stamp, s.option(OptionKind::DropOne).cuts);
        s.ok(Command::RequestRecovery {
            stamp,
            cuts,
            by: "Dana".into(),
        });
        if next {
            s.ok(Command::NextCue);
        } else {
            s.take(OptionKind::TrimEvenly);
        }
        assert_eq!(s.view().request.unwrap().status, want);
    }
}

#[test]
fn a_trusted_lead_applies_directly() {
    let mut s = Show::conference().start(at(10, 12));
    s.ok(Command::SetLeadApplies { on: true });
    let (stamp, cuts) = (s.view().stamp, s.option(OptionKind::DropOne).cuts);
    s.ok(Command::RequestRecovery {
        stamp,
        cuts,
        by: "Dana".into(),
    });
    assert_eq!(s.lengths(), [45, 40, 20, 0, 60, 30]);
    assert_eq!(s.view().request.unwrap().status, RequestStatus::Accepted);
    assert!(s.view().can_undo, "the operator can still take it back");
}

#[test]
fn a_new_rundown_forgets_undo_and_requests() {
    let mut s = Show::conference().start(at(10, 12));
    s.take(OptionKind::DropOne);
    let rundown = s.e.project().rundown.clone();
    s.ok(Command::SetRundown { rundown });
    assert!(!s.view().can_undo);
    assert_eq!(s.view().request, None);
}

#[test]
fn shows_saved_before_this_existed_still_open() {
    let mut json = serde_json::to_value(Segment::new("A", mins(5))).unwrap();
    for field in ["original_planned", "dropped", "protected"] {
        json.as_object_mut().unwrap().remove(field).expect(field);
    }
    let seg: Segment = serde_json::from_value(json).unwrap();
    assert!(!seg.dropped && !seg.protected && seg.original_planned.is_none());

    let s = Show::conference().start(at(10, 12));
    let mut json = serde_json::to_value(s.e.project()).unwrap();
    let settings = json["settings"].as_object_mut().unwrap();
    settings.remove("lead_applies").expect("lead_applies");
    let project: Project = serde_json::from_value(json).unwrap();
    assert!(!project.settings.lead_applies);

    let mut json = serde_json::to_value(s.e.export_runtime(s.now, 0)).unwrap();
    json.as_object_mut()
        .unwrap()
        .remove("uncut")
        .expect("uncut");
    let runtime: engine::RuntimeState = serde_json::from_value(json).unwrap();
    assert!(runtime.uncut.is_empty());
}

prop_compose! {
    fn segment(clock: bool)(
        seconds in 30u64..5400,
        gap in 0u32..20,
        kind in 0u8..10,
        protected in prop::bool::weighted(0.2),
    ) -> (Segment, u32, bool, bool) {
        let mut seg = Segment::new("x", Duration::from_secs(seconds));
        seg.protected = protected;
        (seg, gap, clock && kind < 5, kind < 2)
    }
}

/// A rundown whose scheduled starts follow the lengths, with some gaps.
fn rundown() -> impl Strategy<Value = Vec<Segment>> {
    any::<bool>()
        .prop_flat_map(|clock| proptest::collection::vec(segment(clock), 2..14))
        .prop_map(|items| {
            let mut cursor = 9 * 60 * 60;
            items
                .into_iter()
                .map(|(mut seg, gap, timed, anchor)| {
                    if timed {
                        let minutes = (cursor as u32 / 60) + gap;
                        cursor = minutes as u64 * 60;
                        seg.scheduled_start = Some(TimeOfDay::from_minutes(minutes));
                        seg.anchor = anchor;
                    }
                    cursor += seg.planned.as_secs();
                    seg
                })
                .collect()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn suggestions_keep_their_promises(
        segments in rundown(),
        late in 0i64..7200,
        cue in 0usize..4,
    ) {
        let mut s = Show::new(segments).start(at(9, 0));
        for _ in 0..cue {
            s.ok(Command::NextCue);
        }
        // Late by the clock, and by the difference where there is no clock.
        s.ok(Command::AdjustTimer { delta_ms: late * 1000 });
        let view = s.view();
        let first = s.e.current_index().unwrap() + 1;

        for option in &view.options {
            for cut in &option.cuts {
                let i = s.e.project().rundown.index_of(cut.id).unwrap();
                let seg = &s.e.project().rundown.segments[i];
                prop_assert!(i >= first && !seg.protected);
                if cut.dropped {
                    prop_assert!(!seg.is_hard_anchor());
                } else {
                    prop_assert!(cut.planned >= mins(5) && cut.planned < seg.planned);
                    prop_assert_eq!((seg.planned - cut.planned).as_millis() % 60_000, 0);
                }
            }
            prop_assert_eq!(option.goals.len(), view.goals.len());
            for (before, after) in view.goals.iter().zip(&option.goals) {
                prop_assert_eq!(before.anchor, after.anchor);
                prop_assert!(after.over_ms <= before.over_ms, "never makes it worse");
                if option.kind != OptionKind::DropOne {
                    prop_assert!(after.over_ms > -60_000, "never cuts a minute too many");
                }
            }
        }
        // If even cutting everything to the limit cannot meet a goal, the
        // suggestion must come as close as that does.
        if let Some(trim) = view.options.iter().find(|o| o.kind == OptionKind::TrimEvenly) {
            let all: Vec<Cut> = view.items.iter().filter_map(|item| {
                let most = (item.planned_ms as i64 - 5 * MIN) / MIN;
                (most > 0).then(|| Cut {
                    id: item.id,
                    planned: Duration::from_millis(item.planned_ms - (most * MIN) as u64),
                    dropped: false,
                })
            }).collect();
            let best = s.e.recovery_outcome(&all, s.now, s.tod).unwrap();
            for (got, best) in trim.goals.iter().zip(&best) {
                prop_assert!(got.over_ms <= best.over_ms.max(29_999), "{:?} vs {:?}", got, best);
            }
        }

        // Applying gives exactly what was promised, and undo exactly undoes.
        for option in view.options {
            let before = s.e.project().rundown.clone();
            let stamp = s.view().stamp;
            s.ok(Command::ApplyRecovery { stamp, cuts: option.cuts });
            let left: Vec<_> = option.goals.iter().filter(|g| g.over_ms >= 30_000).cloned().collect();
            prop_assert_eq!(s.view().goals, left);
            s.ok(Command::UndoRecovery);
            prop_assert_eq!(&s.e.project().rundown, &before);
        }
    }
}
