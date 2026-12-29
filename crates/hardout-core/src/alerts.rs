//! When to sound the end-of-time bell.
//!
//! Rewritten in Rust from `timer-alerts.js` in ProTimer by Srdjan Kotarlic
//! (MIT, see THIRD_PARTY_NOTICES.md), whose test scenarios are kept below:
//! <https://github.com/srdjankotarlic/protimer/blob/ce2daafa75589d20635a2c89bf0866a2952cdc52/timer-alerts.js>

/// Spots a countdown running out, once per run-out.
///
/// Seeing time on the timer arms it; reaching zero disarms it whether or not
/// the bell rings. So it never rings for a timer that was already over, nor
/// again on resuming one that was paused past zero.
#[derive(Debug, Clone, Default)]
pub struct ZeroCrossing {
    armed: bool,
}

impl ZeroCrossing {
    /// Observe the timer (`None` when no segment is live). Returns true when
    /// it has just run out.
    pub fn observe(&mut self, remaining_ms: Option<i64>, running: bool) -> bool {
        let has_time = remaining_ms.is_some_and(|ms| ms > 0);
        let ran_out = self.armed && running && remaining_ms.is_some() && !has_time;
        self.armed = has_time;
        ran_out
    }

    /// Forget the timer, as when another segment goes live.
    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed a run of `(remaining, running)` observations; collect the rings.
    fn rings(steps: &[(i64, bool)]) -> Vec<bool> {
        let mut z = ZeroCrossing::default();
        steps
            .iter()
            .map(|&(ms, running)| z.observe(Some(ms), running))
            .collect()
    }

    #[test]
    fn rings_once_at_zero_however_often_it_is_observed() {
        assert_eq!(
            rings(&[(1000, true), (1, true), (0, true), (0, true), (-50, true)]),
            [false, false, true, false, false]
        );
    }

    #[test]
    fn a_timer_that_starts_expired_never_rings() {
        assert_eq!(rings(&[(0, true), (-1000, true)]), [false, false]);
        assert_eq!(rings(&[(-1000, true), (-2000, true)]), [false, false]);
    }

    #[test]
    fn a_waiting_timer_is_armed_before_it_starts() {
        assert_eq!(rings(&[(1000, false), (-1, true)]), [false, true]);
    }

    #[test]
    fn pausing_before_zero_keeps_the_ring() {
        assert_eq!(
            rings(&[
                (1000, true),
                (600, false),
                (600, false),
                (1, true),
                (0, true)
            ]),
            [false, false, false, false, true]
        );
    }

    #[test]
    fn pausing_at_or_past_zero_uses_it_up() {
        for at in [0, -1] {
            assert_eq!(
                rings(&[(1000, true), (at, false), (at, true), (-1000, true)]),
                [false; 4]
            );
        }
    }

    #[test]
    fn a_reset_or_added_time_rearms() {
        assert_eq!(
            rings(&[(1000, true), (-500, true), (1500, true), (0, true)]),
            [false, true, false, true]
        );
        assert_eq!(
            rings(&[
                (1000, true),
                (0, true),
                (2000, false),
                (2000, true),
                (0, true)
            ]),
            [false, true, false, false, true]
        );
    }

    #[test]
    fn a_long_gap_between_observations_rings_once() {
        let day = 86_400_000;
        assert_eq!(
            rings(&[(1000, true), (-2 * day, true), (-4 * day, true)]),
            [false, true, false]
        );
    }

    #[test]
    fn no_live_segment_disarms() {
        let mut z = ZeroCrossing::default();
        z.observe(Some(1000), true);
        assert!(!z.observe(None, false));
        assert!(!z.observe(Some(0), true));
        // ...and the next run still works.
        assert!(!z.observe(Some(100), true));
        assert!(z.observe(Some(0), true));
    }
}
