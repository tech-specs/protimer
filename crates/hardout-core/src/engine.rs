use crate::alerts::ZeroCrossing;
use crate::command::Command;
use crate::crew::{project_times, CrewTimer, CrewView, CurrentCue};
use crate::event::Event;
use crate::ledger::{RunId, RunOutcome, SegmentRun};
use crate::message::DisplayMessage;
use crate::project::{Project, SchedulePolicy};
use crate::recovery::{
    check_cuts, Cut, Goal, RecoveryRequest, RecoveryView, RequestStatus, Situation, Uncut,
};
use crate::rundown::{Segment, Thresholds};
use crate::snapshot::{
    CueInfo, CueView, MessageView, Phase, ShowMode, StateSnapshot, TimerView, TrtView,
};
use crate::timer::{compute_phase, ShowClock, SpeakerTimer};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Serializable runtime position, persisted alongside autosaves so a crash
/// mid-show can be recovered (cue position, actuals, timer/TRT accumulation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeState {
    pub current_index: Option<usize>,
    /// Stable identity of the live cue; preferred over `current_index` on
    /// restore so rundown edits between checkpoint and recovery can't shift
    /// the operator onto the wrong segment.
    #[serde(default)]
    pub current_segment_id: Option<crate::rundown::SegmentId>,
    /// The append-only run ledger (see `crate::ledger`).
    #[serde(default)]
    pub runs: Vec<SegmentRun>,
    /// Index into `runs` from which the schedule diff counts, so a recovered
    /// show does not get back the overrun a hard anchor already settled.
    /// Absent in checkpoints written before this field existed.
    #[serde(default)]
    pub anchor_baseline: Option<usize>,
    /// What Undo puts back after getting back on time.
    #[serde(default)]
    pub uncut: Vec<Uncut>,
    pub timer_accumulated_ms: u64,
    pub timer_adjustment_ms: i64,
    pub timer_was_running: bool,
    pub trt_accumulated_ms: u64,
    pub trt_was_running: bool,
    /// Wall-clock stamp (epoch ms) at export, so recovery can offer to include
    /// the time that passed while the app was down.
    pub wall_ms: u64,
    /// Monotonic checkpoint generation, paired durably with the project
    /// autosave it belongs to (see hardout-persist).
    #[serde(default)]
    pub generation: u64,
}

/// The authoritative show state machine. Lives inside one actor task; nothing
/// else holds mutable show state. All methods take `now: Instant` so behavior
/// is deterministic under test.
pub struct Engine {
    project: Project,
    current_index: Option<usize>,
    timer: SpeakerTimer,
    trt: ShowClock,
    /// Append-only history of stage occurrences. Never truncated except by a
    /// new show plan (SetRundown / LoadProject).
    ledger: Vec<SegmentRun>,
    /// Index of the currently-live run in `ledger`.
    live_run: Option<usize>,
    /// Last wall clock seen via `apply_with_wall` (0 in deterministic tests);
    /// used only to stamp ledger entries, never for timing math.
    last_wall_ms: u64,
    message: Option<DisplayMessage>,
    blackout: bool,
    flash_seq: u64,
    zero_crossing: ZeroCrossing,
    time_up_seq: u64,
    theme_rev: u32,
    layout_rev: u32,
    rundown_rev: u32,
    doc_rev: u32,
    seq: u64,
    last_phase: Phase,
    /// Session authority: Setup vs armed Show. Not part of the project doc.
    show_mode: ShowMode,
    /// Ledger index from which runs count toward the schedule diff. Moves
    /// forward when a hard anchor is entered; never rewrites history.
    anchor_baseline: usize,
    /// Renewed whenever the rundown or the cue changes. Random, not a counter,
    /// so that a page left open across a restart cannot match by accident.
    plan_stamp: Uuid,
    /// What Undo puts back.
    uncut: Vec<Uncut>,
    /// The latest one, kept after it is answered so the lead sees the answer.
    request: Option<RecoveryRequest>,
}

impl Engine {
    pub fn new(project: Project) -> Self {
        let trt_mode = project.settings.trt_mode;
        Self {
            project,
            current_index: None,
            timer: SpeakerTimer::default(),
            trt: ShowClock::with_mode(trt_mode),
            ledger: Vec::new(),
            live_run: None,
            last_wall_ms: 0,
            message: None,
            blackout: false,
            flash_seq: 0,
            zero_crossing: ZeroCrossing::default(),
            time_up_seq: 0,
            theme_rev: 0,
            layout_rev: 0,
            rundown_rev: 0,
            doc_rev: 0,
            seq: 0,
            last_phase: Phase::Idle,
            show_mode: ShowMode::Setup,
            anchor_baseline: 0,
            plan_stamp: Uuid::new_v4(),
            uncut: Vec::new(),
            request: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }

    pub fn ledger(&self) -> &[SegmentRun] {
        &self.ledger
    }

    pub fn show_mode(&self) -> ShowMode {
        self.show_mode
    }

    /// Destructive/structural commands blocked while Show Mode is armed.
    /// Live transport, messaging, and mode changes remain allowed.
    /// Saving a layout *draft* is allowed (prep next look without touching
    /// the stage); **publishing** / assigning / removing layouts is not.
    fn show_mode_reject_reason(cmd: &Command) -> Option<&'static str> {
        use Command::*;
        match cmd {
            ResetTimer { confirm: false } => {
                Some("reset requires confirm while Show Mode is armed (Shift+R or confirm)")
            }
            ResetTrt { confirm: false } => {
                Some("TRT reset requires confirm while Show Mode is armed")
            }
            UpsertSegment { .. }
            | RemoveSegment { .. }
            | MoveSegment { .. }
            | SetRundown { .. }
            | AppendSegments { .. }
            | SetTheme { .. }
            | SetDefaultThresholds { .. }
            | SetAutoStart { .. }
            | SetSchedulePolicy { .. }
            | PublishLayout { .. }
            | RemoveLayout { .. }
            | AssignLayout { .. }
            | SetOutputs { .. }
            | LoadProject { .. } => {
                Some("structural change blocked while Show Mode is armed — exit Show Mode first")
            }
            // Draft save / discard never mutates live outputs.
            UpsertLayout { .. } | DiscardLayoutDraft { .. } => None,
            _ => None,
        }
    }

    fn current_segment(&self) -> Option<&Segment> {
        self.current_index
            .and_then(|i| self.project.rundown.segments.get(i))
    }

    fn effective_thresholds(&self) -> Thresholds {
        self.current_segment()
            .and_then(|s| s.thresholds)
            .unwrap_or(self.project.settings.default_thresholds)
    }

    /// Close the live run, if any. Closing is the one legitimate transition
    /// out of `Live` (a live run isn't a completed fact yet); after closing,
    /// runs are never mutated and never deleted. `abandoned` marks a PrevCue
    /// retreat (or a live segment being edited away): its time is preserved
    /// as history but does not count toward the schedule.
    fn close_live_run(&mut self, now: Instant, abandoned: bool) {
        if let Some(i) = self.live_run.take() {
            let touched = self.timer.is_running() || !self.timer.elapsed(now).is_zero();
            let run = &mut self.ledger[i];
            run.actual = self.timer.elapsed(now);
            run.outcome = if abandoned {
                RunOutcome::Abandoned
            } else if touched {
                RunOutcome::Completed
            } else {
                RunOutcome::Skipped
            };
            run.ended_wall_ms = Some(self.last_wall_ms);
        }
    }

    fn enter_cue(&mut self, index: Option<usize>, now: Instant, auto_start: bool) -> Vec<Event> {
        debug_assert!(
            self.live_run.is_none(),
            "close the live run before entering a cue"
        );
        self.current_index = index;
        self.timer.reset();
        self.zero_crossing.disarm();
        // A hard anchor starts at its scheduled time no matter what ran long
        // before it, so on entry the show IS on schedule by definition:
        // close every prior run out of the effective set by marking this the
        // new baseline. History is untouched (the ledger is append-only) —
        // only the diff's starting point moves.
        if self.current_segment().is_some_and(Segment::is_hard_anchor) {
            self.anchor_baseline = self.ledger.len();
        }
        if let Some(seg) = self.current_segment() {
            // A fresh occurrence: supersedes older runs of this segment by
            // being newer, without touching them.
            self.ledger.push(SegmentRun {
                run_id: RunId::new(),
                segment_id: seg.id,
                title: seg.title.clone(),
                planned: seg.planned,
                actual: Duration::ZERO,
                outcome: RunOutcome::Live,
                started_wall_ms: self.last_wall_ms,
                ended_wall_ms: None,
            });
            self.live_run = Some(self.ledger.len() - 1);
            if auto_start {
                self.timer.start(now);
            }
        }
        let mut events = vec![Event::CueChanged { index }];
        if let Some(seg) = index.and_then(|i| self.project.rundown.segments.get_mut(i)) {
            if std::mem::take(&mut seg.dropped) {
                events.push(Event::RundownChanged);
            }
        }
        events
    }

    /// Like [`Engine::apply`], additionally recording the caller's wall clock
    /// for ledger stamps. Timing math never uses it.
    pub fn apply_with_wall(&mut self, cmd: Command, now: Instant, wall_ms: u64) -> Vec<Event> {
        self.last_wall_ms = wall_ms;
        self.apply(cmd, now)
    }

    /// Apply one command; returns events for the operator activity log.
    pub fn apply(&mut self, cmd: Command, now: Instant) -> Vec<Event> {
        use Command::*;

        // Show Mode authority is enforced here — not only in the UI.
        if self.show_mode == ShowMode::Show {
            if let Some(reason) = Self::show_mode_reject_reason(&cmd) {
                return vec![Event::CommandRejected {
                    reason: reason.to_string(),
                }];
            }
        }

        // Explicit freshness: any applied document mutation bumps `doc_rev`
        // (document commands never recurse into other document commands, so
        // no double count). Rundown content changes additionally bump
        // `rundown_rev` below, keyed off the events actually produced.
        let is_doc = cmd.mutates_document();

        let mut events = match cmd {
            StartTimer => {
                if self.current_index.is_some() {
                    if self.timer.is_running() {
                        vec![]
                    } else {
                        self.timer.start(now);
                        vec![Event::TimerStarted]
                    }
                } else if let Some(first) = self.project.rundown.next_index(None) {
                    let mut ev = self.enter_cue(Some(first), now, false);
                    self.timer.start(now);
                    ev.push(Event::TimerStarted);
                    ev
                } else {
                    vec![]
                }
            }
            PauseTimer => {
                if self.timer.is_running() {
                    self.timer.pause(now);
                    vec![Event::TimerPaused]
                } else {
                    vec![]
                }
            }
            ToggleTimer => {
                if self.timer.is_running() {
                    self.apply(PauseTimer, now)
                } else {
                    self.apply(StartTimer, now)
                }
            }
            ResetTimer { confirm: _ } => {
                self.timer.reset();
                vec![Event::TimerReset]
            }
            AdjustTimer { delta_ms } => {
                self.timer.adjust(delta_ms);
                vec![Event::TimerAdjusted { delta_ms }]
            }
            NextCue => match self.project.rundown.next_index(self.current_index) {
                Some(next) => {
                    self.close_live_run(now, false);
                    self.enter_cue(Some(next), now, self.project.settings.auto_start_on_advance)
                }
                None => vec![],
            },
            PrevCue => match self
                .current_index
                .and_then(|i| self.project.rundown.prev_index(i))
            {
                Some(prev) => {
                    // Going back abandons the current run (history retained,
                    // time not counted) and opens a fresh run for the previous
                    // segment — which supersedes its older completed run
                    // without deleting it.
                    self.close_live_run(now, true);
                    self.enter_cue(Some(prev), now, false)
                }
                _ => vec![],
            },
            JumpToCue { id } => match self.project.rundown.index_of(id) {
                Some(i) => self.apply(JumpToIndex { index: i }, now),
                None => vec![],
            },
            JumpToIndex { index } => {
                if index >= self.project.rundown.segments.len() || Some(index) == self.current_index
                {
                    vec![]
                } else {
                    self.close_live_run(now, false);
                    self.enter_cue(
                        Some(index),
                        now,
                        self.project.settings.auto_start_on_advance,
                    )
                }
            }
            StartTrt => {
                if !self.trt.is_running() {
                    self.trt.start(now);
                    vec![Event::TrtStarted]
                } else {
                    vec![]
                }
            }
            PauseTrt => {
                if self.trt.is_running() {
                    self.trt.pause(now);
                    vec![Event::TrtPaused]
                } else {
                    vec![]
                }
            }
            ResetTrt { confirm: _ } => {
                self.trt.reset();
                vec![Event::TrtReset]
            }
            SetTrtMode { mode } => {
                self.trt.mode = mode;
                self.project.settings.trt_mode = mode;
                vec![]
            }
            PauseAll => {
                let mut ev = vec![];
                if self.timer.is_running() {
                    self.timer.pause(now);
                    ev.push(Event::TimerPaused);
                }
                if self.trt.is_running() {
                    self.trt.pause(now);
                    ev.push(Event::TrtPaused);
                }
                ev
            }
            SetMessage {
                text,
                flash,
                auto_clear_ms,
            } => {
                self.message = Some(DisplayMessage {
                    text: text.clone(),
                    flash,
                    expires_at: auto_clear_ms.map(|ms| now + Duration::from_millis(ms)),
                });
                vec![Event::MessageSet { text }]
            }
            MessagePreset { n } => {
                match self
                    .project
                    .settings
                    .message_presets
                    .get((n as usize).saturating_sub(1))
                    .cloned()
                {
                    Some(preset) => self.apply(
                        SetMessage {
                            text: preset.text,
                            flash: preset.flash,
                            auto_clear_ms: preset.auto_clear_ms,
                        },
                        now,
                    ),
                    None => vec![], // unknown preset: no-op, never a crash
                }
            }
            ClearMessage => {
                if self.message.take().is_some() {
                    vec![Event::MessageCleared]
                } else {
                    vec![]
                }
            }
            Blackout { on } => {
                if self.blackout != on {
                    self.blackout = on;
                    vec![Event::BlackoutChanged { on }]
                } else {
                    vec![]
                }
            }
            FlashDisplays => {
                self.flash_seq += 1;
                vec![Event::Flash]
            }
            UpsertSegment { segment, at } => {
                // Edited by hand since: no longer what Undo remembers.
                self.uncut.retain(|u| u.id != segment.id);
                let segs = &mut self.project.rundown.segments;
                if let Some(existing) = segs.iter_mut().find(|s| s.id == segment.id) {
                    *existing = segment;
                } else {
                    let at = at.unwrap_or(segs.len()).min(segs.len());
                    segs.insert(at, segment);
                    // Keep the operator on the same segment if one was live.
                    if let Some(cur) = self.current_index {
                        if at <= cur {
                            self.current_index = Some(cur + 1);
                        }
                    }
                }
                vec![Event::RundownChanged]
            }
            RemoveSegment { id } => {
                let Some(i) = self.project.rundown.index_of(id) else {
                    return vec![];
                };
                self.project.rundown.segments.remove(i);
                // History stays; the segment's runs simply stop counting
                // toward the diff because the segment left the plan.
                match self.current_index {
                    Some(cur) if i == cur => {
                        self.close_live_run(now, true);
                        self.current_index = None;
                        self.timer.reset();
                    }
                    Some(cur) if i < cur => self.current_index = Some(cur - 1),
                    _ => {}
                }
                vec![Event::RundownChanged]
            }
            MoveSegment { id, to } => {
                let Some(from) = self.project.rundown.index_of(id) else {
                    return vec![];
                };
                let current_id = self.current_segment().map(|s| s.id);
                let seg = self.project.rundown.segments.remove(from);
                let to = to.min(self.project.rundown.segments.len());
                self.project.rundown.segments.insert(to, seg);
                if let Some(cid) = current_id {
                    self.current_index = self.project.rundown.index_of(cid);
                }
                vec![Event::RundownChanged]
            }
            SetRundown { rundown } => {
                // A new show plan starts a new ledger.
                self.project.rundown = rundown;
                self.current_index = None;
                self.timer.reset();
                self.ledger.clear();
                self.anchor_baseline = 0;
                self.live_run = None;
                self.uncut.clear();
                self.request = None;
                vec![Event::RundownChanged, Event::CueChanged { index: None }]
            }
            AppendSegments { segments } => {
                self.project.rundown.segments.extend(segments);
                vec![Event::RundownChanged]
            }
            SetTheme { theme } => {
                self.project.theme = theme;
                self.theme_rev += 1;
                vec![Event::ThemeChanged]
            }
            SetDefaultThresholds { thresholds } => {
                self.project.settings.default_thresholds = thresholds;
                vec![]
            }
            SetAutoStart { on } => {
                self.project.settings.auto_start_on_advance = on;
                vec![]
            }
            SetSchedulePolicy { policy } => {
                self.project.settings.schedule_policy = policy;
                vec![]
            }
            SetTimeUpBell { on } => {
                self.project.settings.time_up_bell = on;
                vec![]
            }
            ApplyRecovery { stamp, cuts } => match self.check_recovery(stamp, &cuts) {
                Ok(()) => self.apply_cuts(cuts),
                Err(reason) => return vec![Event::CommandRejected { reason }],
            },
            RequestRecovery { stamp, cuts, by } => {
                if let Err(reason) = self.check_recovery(stamp, &cuts) {
                    return vec![Event::CommandRejected { reason }];
                }
                if self.request_waiting() {
                    return vec![Event::CommandRejected {
                        reason: "another request is already waiting for the operator".into(),
                    }];
                }
                let by: String = by.chars().filter(|c| !c.is_control()).take(40).collect();
                let by = by.trim().to_string();
                self.request = Some(RecoveryRequest {
                    by: by.clone(),
                    items: cuts
                        .iter()
                        .filter_map(|c| self.project.rundown.index_of(c.id))
                        .map(|i| (&self.project.rundown.segments[i]).into())
                        .collect(),
                    cuts: cuts.clone(),
                    status: RequestStatus::Waiting,
                });
                let mut ev = vec![Event::RecoveryRequested { by }];
                if self.project.settings.lead_applies {
                    ev.extend(self.apply_cuts(cuts));
                }
                ev
            }
            DeclineRecovery => {
                if self.answer_request(RequestStatus::Declined) {
                    vec![Event::RecoveryDeclined]
                } else {
                    vec![]
                }
            }
            UndoRecovery => {
                let ahead = self.first_ahead();
                let rundown = &mut self.project.rundown;
                let mut undone = false;
                for old in std::mem::take(&mut self.uncut) {
                    if let Some(i) = rundown.index_of(old.id).filter(|&i| i >= ahead) {
                        let seg = &mut rundown.segments[i];
                        seg.planned = old.planned;
                        seg.original_planned = old.original_planned;
                        seg.dropped = old.dropped;
                        undone = true;
                    }
                }
                undone
                    .then_some(Event::RecoveryUndone)
                    .into_iter()
                    .collect()
            }
            RestoreOriginals => {
                let ahead = self.first_ahead();
                let cut = self.project.rundown.segments.iter_mut().skip(ahead);
                let mut restored = false;
                for seg in cut.filter(|s| s.dropped || s.original_planned.is_some()) {
                    seg.planned = seg.baseline();
                    seg.original_planned = None;
                    seg.dropped = false;
                    restored = true;
                }
                self.uncut.clear();
                restored
                    .then_some(Event::RecoveryUndone)
                    .into_iter()
                    .collect()
            }
            SetLeadApplies { on } => {
                self.project.settings.lead_applies = on;
                vec![]
            }
            SetShowMode { mode } => {
                if self.show_mode == mode {
                    vec![]
                } else {
                    self.show_mode = mode;
                    vec![Event::ShowModeChanged { mode }]
                }
            }
            UpsertLayout { layout } => {
                // Editor save → draft only. Live published layouts and
                // layout_rev are untouched so stage outputs stay put.
                if let Some(slot) = self
                    .project
                    .layout_drafts
                    .iter_mut()
                    .find(|l| l.id == layout.id)
                {
                    *slot = layout;
                } else {
                    self.project.layout_drafts.push(layout);
                }
                vec![Event::LayoutDraftChanged]
            }
            PublishLayout { id } => {
                let draft = self
                    .project
                    .layout_drafts
                    .iter()
                    .find(|l| l.id == id)
                    .cloned();
                if let Some(layout) = draft {
                    self.project.layout_drafts.retain(|l| l.id != id);
                    if let Some(slot) = self.project.layouts.iter_mut().find(|l| l.id == layout.id)
                    {
                        *slot = layout;
                    } else {
                        self.project.layouts.push(layout);
                    }
                    self.layout_rev += 1;
                    vec![Event::LayoutsChanged]
                } else {
                    // Already published with no pending draft — no-op.
                    vec![]
                }
            }
            DiscardLayoutDraft { id } => {
                let before = self.project.layout_drafts.len();
                self.project.layout_drafts.retain(|l| l.id != id);
                if self.project.layout_drafts.len() == before {
                    vec![]
                } else {
                    vec![Event::LayoutDraftChanged]
                }
            }
            RemoveLayout { id } => {
                self.project.layouts.retain(|l| l.id != id);
                self.project.layout_drafts.retain(|l| l.id != id);
                self.project
                    .outputs
                    .iter_mut()
                    .filter(|o| o.layout_id == id)
                    .for_each(|o| o.layout_id = "builtin.stage".to_string());
                self.layout_rev += 1;
                vec![Event::LayoutsChanged]
            }
            AssignLayout { window, layout_id } => {
                if let Some(out) = self
                    .project
                    .outputs
                    .iter_mut()
                    .find(|o| o.window_id == window)
                {
                    out.layout_id = layout_id.clone();
                } else {
                    self.project.outputs.push(crate::project::OutputConfig {
                        window_id: window.clone(),
                        monitor: None,
                        layout_id: layout_id.clone(),
                    });
                }
                self.layout_rev += 1;
                vec![Event::OutputsChanged]
            }
            SetOutputs { outputs } => {
                self.project.outputs = outputs;
                self.layout_rev += 1;
                vec![Event::OutputsChanged]
            }
            LoadProject { project } => {
                self.trt = ShowClock::with_mode(project.settings.trt_mode);
                self.project = project;
                self.current_index = None;
                self.timer.reset();
                self.ledger.clear();
                self.anchor_baseline = 0;
                self.live_run = None;
                self.uncut.clear();
                self.request = None;
                self.message = None;
                self.blackout = false;
                self.theme_rev += 1;
                self.layout_rev += 1;
                // Loading a project always returns to Setup — new show plan.
                self.show_mode = ShowMode::Setup;
                vec![Event::ProjectLoaded, Event::CueChanged { index: None }]
            }
        };
        let rundown_changed = events.iter().any(|e| {
            matches!(
                e,
                Event::RundownChanged
                    | Event::ProjectLoaded
                    | Event::RecoveryApplied { .. }
                    | Event::RecoveryUndone
            )
        });
        // A cue can change the rundown too, by bringing back a dropped segment.
        if is_doc || rundown_changed {
            self.doc_rev += 1;
        }
        if rundown_changed {
            self.rundown_rev += 1;
        }
        if rundown_changed || events.iter().any(|e| matches!(e, Event::CueChanged { .. })) {
            self.plan_stamp = Uuid::new_v4();
            self.answer_request(RequestStatus::Lapsed);
        }
        events.extend(self.check_time_up(now));
        events.extend(self.check_phase(now));
        events
    }

    /// Changes with the project, whichever command changed it.
    pub fn doc_rev(&self) -> u32 {
        self.doc_rev
    }

    /// Index of the first segment that has not had its turn.
    fn first_ahead(&self) -> usize {
        self.current_index.map_or(0, |i| i + 1)
    }

    fn request_waiting(&self) -> bool {
        self.request
            .as_ref()
            .is_some_and(|r| r.status == RequestStatus::Waiting)
    }

    /// False if no request was waiting.
    fn answer_request(&mut self, answer: RequestStatus) -> bool {
        let waiting = self.request_waiting();
        if let Some(r) = self.request.as_mut().filter(|_| waiting) {
            r.status = answer;
        }
        waiting
    }

    fn check_recovery(&self, stamp: Uuid, cuts: &[Cut]) -> Result<(), String> {
        if stamp != self.plan_stamp {
            return Err("the show has moved on: look at the new options".into());
        }
        if cuts.is_empty() {
            return Err("nothing was chosen".into());
        }
        check_cuts(&self.project.rundown, self.first_ahead(), cuts).map_err(Into::into)
    }

    /// Make cuts that [`Engine::check_recovery`] has passed.
    fn apply_cuts(&mut self, cuts: Vec<Cut>) -> Vec<Event> {
        let as_asked = self.request.as_ref().is_some_and(|r| r.cuts == cuts);
        self.answer_request(if as_asked {
            RequestStatus::Accepted
        } else {
            RequestStatus::Declined
        });
        self.uncut.clear();
        for cut in &cuts {
            let Some(i) = self.project.rundown.index_of(cut.id) else {
                continue;
            };
            let seg = &mut self.project.rundown.segments[i];
            self.uncut.push(Uncut {
                id: seg.id,
                planned: seg.planned,
                original_planned: seg.original_planned,
                dropped: seg.dropped,
            });
            if cut.dropped {
                seg.dropped = true;
            } else {
                seg.cut_to(cut.planned);
            }
        }
        vec![Event::RecoveryApplied {
            segments: cuts.len(),
        }]
    }

    fn situation(&self, now: Instant, tod_ms: Option<i64>) -> Situation<'_> {
        Situation {
            rundown: &self.project.rundown,
            current: self.current_cue(now),
            now_ms: tod_ms,
            armed: self.show_mode == ShowMode::Show,
            behind_ms: self.behind_at_cue_end(now),
        }
    }

    /// The duration-chain diff as it will be when the current cue ends.
    fn behind_at_cue_end(&self, now: Instant) -> i64 {
        let ending = self.current_segment().map_or(0, |seg| {
            let elapsed = self.timer.elapsed(now).as_millis() as i64;
            let left = self.timer.remaining_ms(seg.planned, now).max(0);
            let baseline = seg.baseline().as_millis() as i64;
            elapsed + left - baseline - (elapsed - baseline).max(0)
        });
        self.chain_diff_ms(now) + ending
    }

    /// What will be missed as things stand, and the ways to win time back.
    /// `tod_ms` is the same show-day time of day [`Engine::snapshot_at`] takes.
    pub fn recovery(&self, now: Instant, tod_ms: Option<i64>) -> RecoveryView {
        let (goals, items, options) = self.situation(now, tod_ms).suggest();
        let ahead = self.first_ahead();
        let is_ahead = |id| {
            self.project
                .rundown
                .index_of(id)
                .is_some_and(|i| i >= ahead)
        };
        RecoveryView {
            stamp: self.plan_stamp,
            goals,
            items,
            options,
            request: self.request.clone(),
            lead_applies: self.project.settings.lead_applies,
            can_undo: self.uncut.iter().any(|u| is_ahead(u.id)),
            can_restore: self
                .project
                .rundown
                .segments
                .iter()
                .skip(ahead)
                .any(|s| s.dropped || s.original_planned.is_some()),
        }
    }

    /// How the goals missed now would stand after these cuts.
    pub fn recovery_outcome(
        &self,
        cuts: &[Cut],
        now: Instant,
        tod_ms: Option<i64>,
    ) -> Result<Vec<Goal>, &'static str> {
        check_cuts(&self.project.rundown, self.first_ahead(), cuts)?;
        Ok(self.situation(now, tod_ms).outcome(cuts))
    }

    /// Periodic housekeeping: message expiry and phase-crossing events.
    pub fn tick(&mut self, now: Instant) -> Vec<Event> {
        let mut events = vec![];
        if let Some(msg) = &self.message {
            if msg.expires_at.is_some_and(|t| now >= t) {
                self.message = None;
                events.push(Event::MessageCleared);
            }
        }
        events.extend(self.check_time_up(now));
        events.extend(self.check_phase(now));
        events
    }

    fn check_time_up(&mut self, now: Instant) -> Option<Event> {
        let remaining_ms = self
            .current_segment()
            .map(|seg| self.timer.remaining_ms(seg.planned, now));
        self.zero_crossing
            .observe(remaining_ms, self.timer.is_running())
            .then(|| {
                self.time_up_seq += 1;
                Event::TimeUp
            })
    }

    fn check_phase(&mut self, now: Instant) -> Vec<Event> {
        let phase = self.phase(now);
        if phase != self.last_phase {
            self.last_phase = phase;
            vec![Event::PhaseChanged { phase }]
        } else {
            vec![]
        }
    }

    fn phase(&self, now: Instant) -> Phase {
        match self.current_segment() {
            None => Phase::Idle,
            Some(seg) => compute_phase(
                self.timer.remaining_ms(seg.planned, now),
                self.effective_thresholds(),
            ),
        }
    }

    /// Rundown index of the hard anchor the diff restarted at, or 0 when no
    /// anchor has been entered. The run at the baseline is the anchor's own.
    fn closed_before(&self) -> usize {
        self.ledger
            .get(self.anchor_baseline)
            .and_then(|run| self.project.rundown.index_of(run.segment_id))
            .filter(|&i| {
                self.anchor_baseline > 0 || self.project.rundown.segments[i].is_hard_anchor()
            })
            .unwrap_or(0)
    }

    pub fn diff_ms(&self, now: Instant) -> i64 {
        self.diff_ms_at(now, None)
    }

    /// Schedule diff. `tod_ms` is the wall clock as ms since local midnight;
    /// when supplied AND the live segment carries a scheduled start AND the
    /// show runs a fixed schedule, the diff is measured against the clock
    /// (what "behind" means to a producer) instead of the duration chain.
    /// Every other combination keeps the pre-existing behaviour exactly.
    pub fn diff_ms_at(&self, now: Instant, tod_ms: Option<i64>) -> i64 {
        if self.project.settings.schedule_policy == SchedulePolicy::FixedSchedule {
            if let (Some(tod_ms), Some(seg)) = (tod_ms, self.current_segment()) {
                if let Some(diff) = crate::ledger::clock_diff(seg, tod_ms) {
                    return diff;
                }
            }
        }
        self.chain_diff_ms(now)
    }

    /// The diff by durations alone, whatever the clock says.
    fn chain_diff_ms(&self, now: Instant) -> i64 {
        crate::ledger::compute_diff(
            &self.ledger[self.anchor_baseline.min(self.ledger.len())..],
            &self.project.rundown,
            self.current_segment().map(|_| self.timer.elapsed(now)),
            self.project.settings.schedule_policy,
            self.current_index,
            self.closed_before(),
        )
    }

    /// Resolve all monotonic anchors into a plain-number wire snapshot.
    /// `wall_ms` is the caller's wall clock (epoch ms), carried through as
    /// `clock_ms` for display. Callers that do not supply a time of day get
    /// the duration-chain diff — see [`Engine::snapshot_at`].
    pub fn snapshot(&mut self, now: Instant, wall_ms: u64) -> StateSnapshot {
        self.snapshot_at(now, wall_ms, None)
    }

    /// As [`Engine::snapshot`], with the local wall-clock time of day that a
    /// fixed schedule is measured against.
    ///
    /// `tod_ms` is milliseconds since midnight **on the show day**, not since
    /// the most recent midnight: a show running past midnight keeps counting
    /// (02:30 the next morning is 26:30 = 95_400_000 ms), which is exactly
    /// how [`TimeOfDay`](crate::TimeOfDay) stores a past-midnight start, so
    /// the two compare directly.
    ///
    /// Core never reads a clock and knows nothing about time zones, DST or
    /// calendars — deriving this from epoch ms here would silently mean UTC.
    /// The app owns the local calendar and hands the answer in; `None` keeps
    /// the duration-chain diff.
    pub fn snapshot_at(
        &mut self,
        now: Instant,
        wall_ms: u64,
        tod_ms: Option<i64>,
    ) -> StateSnapshot {
        self.seq += 1;
        let seg = self.current_segment();
        let allotted = seg.map(|s| s.planned).unwrap_or_default();
        let cue_info = |s: &Segment| CueInfo {
            id: s.id,
            title: s.title.clone(),
            presenter: s.presenter.clone(),
            notes: s.notes.clone(),
            scheduled_start_ms: s.scheduled_start.map(|t| t.as_ms()),
            anchor: s.anchor,
            planned_ms: s.planned.as_millis() as u64,
        };
        StateSnapshot {
            seq: self.seq,
            timer: TimerView {
                remaining_ms: self.timer.remaining_ms(allotted, now),
                elapsed_ms: self.timer.elapsed(now).as_millis() as u64,
                allotted_ms: allotted.as_millis() as u64,
                adjustment_ms: self.timer.adjustment_ms(),
                running: self.timer.is_running(),
                phase: self.phase(now),
            },
            trt: TrtView {
                elapsed_ms: self.trt.elapsed(now).as_millis() as u64,
                remaining_ms: self.trt.remaining_ms(now),
                mode: self.trt.mode,
                running: self.trt.is_running(),
            },
            diff_ms: self.diff_ms_at(now, tod_ms),
            clock_ms: wall_ms,
            cue: CueView {
                index: self.current_index,
                total: self.project.rundown.segments.len(),
                current: seg.map(cue_info),
                next: self
                    .project
                    .rundown
                    .next_index(self.current_index)
                    .map(|i| cue_info(&self.project.rundown.segments[i])),
            },
            message: self.message.as_ref().map(|m| MessageView {
                text: m.text.clone(),
                flash: m.flash,
                expires_in_ms: m
                    .expires_at
                    .map(|t| t.saturating_duration_since(now).as_millis() as u64),
            }),
            blackout: self.blackout,
            flash_seq: self.flash_seq,
            time_up_seq: self.time_up_seq,
            theme_rev: self.theme_rev,
            layout_rev: self.layout_rev,
            rundown_rev: self.rundown_rev,
            doc_rev: self.doc_rev,
            show_mode: self.show_mode,
        }
    }

    fn current_cue(&self, now: Instant) -> Option<CurrentCue> {
        self.current_index
            .zip(self.current_segment())
            .map(|(index, seg)| CurrentCue {
                index,
                started: self.timer.is_running() || !self.timer.elapsed(now).is_zero(),
                remaining_ms: self.timer.remaining_ms(seg.planned, now),
            })
    }

    /// The rundown with live start-time estimates (see [`crate::crew`]).
    /// `tod_ms` is the same show-day time of day [`Engine::snapshot_at`] takes.
    pub fn crew_view(&self, now: Instant, tod_ms: Option<i64>) -> CrewView {
        let current = self.current_cue(now);
        let timer = current.map(|c| CrewTimer {
            remaining_ms: c.remaining_ms,
            running: self.timer.is_running(),
            phase: self.phase(now),
        });
        let armed = self.show_mode == ShowMode::Show;
        let items = project_times(&self.project.rundown, current, tod_ms, armed);
        CrewView::new(
            self.project.meta.name.clone(),
            self.show_mode,
            timer,
            tod_ms,
            items,
        )
    }

    /// Export the recoverable runtime position (see `RuntimeState`).
    pub fn export_runtime(&self, now: Instant, wall_ms: u64) -> RuntimeState {
        RuntimeState {
            current_index: self.current_index,
            current_segment_id: self.current_segment().map(|s| s.id),
            runs: self.ledger.clone(),
            anchor_baseline: Some(self.anchor_baseline),
            uncut: self.uncut.clone(),
            timer_accumulated_ms: self.timer.elapsed(now).as_millis() as u64,
            timer_adjustment_ms: self.timer.adjustment_ms(),
            timer_was_running: self.timer.is_running(),
            trt_accumulated_ms: self.trt.elapsed(now).as_millis() as u64,
            trt_was_running: self.trt.is_running(),
            wall_ms,
            generation: 0, // stamped by the persistence layer
        }
    }

    /// Restore a crashed show. `downtime` is added to running clocks when the
    /// operator chooses to count the time the app was down; both clocks come
    /// back PAUSED — the operator resumes deliberately.
    pub fn restore_runtime(&mut self, rs: &RuntimeState, downtime: Duration) {
        let gap = |was_running: bool| {
            if was_running {
                downtime
            } else {
                Duration::ZERO
            }
        };
        // Prefer stable segment identity; fall back to the recorded index.
        self.current_index = rs
            .current_segment_id
            .and_then(|id| self.project.rundown.index_of(id))
            .or(rs
                .current_index
                .filter(|&i| i < self.project.rundown.segments.len()));
        self.ledger = rs.runs.clone();
        // Every entry of a cue leaves a run, so without a recorded baseline it
        // is the last run of a hard anchor.
        self.anchor_baseline = rs
            .anchor_baseline
            .or_else(|| {
                self.ledger.iter().rposition(|run| {
                    let index = self.project.rundown.index_of(run.segment_id);
                    index.is_some_and(|i| self.project.rundown.segments[i].is_hard_anchor())
                })
            })
            .unwrap_or(0)
            .min(self.ledger.len());
        self.uncut = rs.uncut.clone();
        self.plan_stamp = Uuid::new_v4();
        // Re-link the live run; a Live entry whose segment no longer matches
        // the restored cue is closed as abandoned — never a dangling fact.
        self.live_run = None;
        if let Some(i) = self
            .ledger
            .iter()
            .rposition(|r| r.outcome == RunOutcome::Live)
        {
            let matches_current = self
                .current_segment()
                .is_some_and(|s| s.id == self.ledger[i].segment_id);
            if matches_current {
                self.live_run = Some(i);
            } else {
                let run = &mut self.ledger[i];
                run.outcome = RunOutcome::Abandoned;
                run.ended_wall_ms = Some(rs.wall_ms);
            }
        }
        self.timer = SpeakerTimer::restore(
            Duration::from_millis(rs.timer_accumulated_ms) + gap(rs.timer_was_running),
            rs.timer_adjustment_ms,
        );
        self.trt = ShowClock::restore(
            Duration::from_millis(rs.trt_accumulated_ms) + gap(rs.trt_was_running),
            self.project.settings.trt_mode,
        );
    }
}
