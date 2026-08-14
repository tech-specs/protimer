//! Property tests: under any command sequence with monotone time, elapsed
//! time never decreases while running, never grows while paused, and the
//! engine never panics.

use proptest::prelude::*;
use protimer_core::*;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
enum Op {
    Start,
    Pause,
    Toggle,
    Reset,
    Adjust(i64),
    Next,
    Prev,
    Jump(usize),
    Advance(u64), // ms of time passing
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        Just(Op::Start),
        Just(Op::Pause),
        Just(Op::Toggle),
        Just(Op::Reset),
        (-120_000i64..120_000).prop_map(Op::Adjust),
        Just(Op::Next),
        Just(Op::Prev),
        (0usize..5).prop_map(Op::Jump),
        (0u64..600_000).prop_map(Op::Advance),
    ]
}

fn project() -> Project {
    let mut p = Project::default();
    p.rundown.segments = (0..4)
        .map(|i| Segment::new(format!("Seg {i}"), Duration::from_secs(300)))
        .collect();
    p
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn elapsed_is_well_behaved(ops in proptest::collection::vec(op_strategy(), 1..80)) {
        let mut engine = Engine::new(project());
        let mut now = Instant::now();
        let mut wall: u64 = 0;
        let mut last_elapsed: u64 = 0;
        let mut last_cue: Option<usize> = None;
        let mut last_running = false;

        let mut last_ledger_len = 0usize;
        for op in ops {
            // Append-only invariant: no command sequence may shrink history.
            prop_assert!(engine.ledger().len() >= last_ledger_len);
            last_ledger_len = engine.ledger().len();
            match op {
                Op::Start => { engine.apply(Command::StartTimer, now); }
                Op::Pause => { engine.apply(Command::PauseTimer, now); }
                Op::Toggle => { engine.apply(Command::ToggleTimer, now); }
                Op::Reset => { engine.apply(Command::ResetTimer { confirm: false }, now); }
                Op::Adjust(d) => { engine.apply(Command::AdjustTimer { delta_ms: d }, now); }
                Op::Next => { engine.apply(Command::NextCue, now); }
                Op::Prev => { engine.apply(Command::PrevCue, now); }
                Op::Jump(i) => { engine.apply(Command::JumpToIndex { index: i }, now); }
                Op::Advance(ms) => {
                    now += Duration::from_millis(ms);
                    wall += ms;
                    engine.tick(now);
                    let snap = engine.snapshot(now, wall);
                    if snap.cue.index == last_cue {
                        if last_running {
                            // Running timer on the same cue: time moves forward.
                            prop_assert!(snap.timer.elapsed_ms >= last_elapsed);
                            prop_assert_eq!(
                                snap.timer.elapsed_ms - last_elapsed, ms,
                                "running timer must advance exactly with time"
                            );
                        } else {
                            prop_assert_eq!(
                                snap.timer.elapsed_ms, last_elapsed,
                                "paused timer must not advance"
                            );
                        }
                    }
                    // remaining + elapsed must always reconstruct allotted + adjustment.
                    prop_assert_eq!(
                        snap.timer.remaining_ms + snap.timer.elapsed_ms as i64,
                        snap.timer.allotted_ms as i64 + snap.timer.adjustment_ms
                    );
                }
            }
            let snap = engine.snapshot(now, wall);
            last_elapsed = snap.timer.elapsed_ms;
            last_cue = snap.cue.index;
            last_running = snap.timer.running;
        }
    }

    #[test]
    fn diff_never_decreases_within_a_segment(
        run_ms in proptest::collection::vec(1_000u64..400_000, 1..10)
    ) {
        // While one segment runs (no cue changes), diff is monotone non-decreasing.
        let mut engine = Engine::new(project());
        let mut now = Instant::now();
        engine.apply(Command::StartTimer, now);
        let mut last_diff = engine.snapshot(now, 0).diff_ms;
        for ms in run_ms {
            now += Duration::from_millis(ms);
            let d = engine.snapshot(now, 0).diff_ms;
            prop_assert!(d >= last_diff);
            last_diff = d;
        }
    }
}
