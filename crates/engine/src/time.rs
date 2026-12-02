//! Time management: turning UCI limits into a soft and a hard time budget.
//!
//! The *soft* limit decides whether to start another iteration; the *hard* limit
//! aborts a search mid-iteration. Fixes L12, where nothing inside the search ever
//! looked at the clock.

use std::time::Duration;

use crate::search::Limits;

/// Assume this many moves remain when the GUI does not say (`movestogo`).
const DEFAULT_MOVES_TO_GO: u32 = 25;
/// Never plan below this, so even a nearly flagged engine returns a move.
const MIN_TIME: Duration = Duration::from_millis(1);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimeBudget {
    pub soft: Option<Duration>,
    pub hard: Option<Duration>,
}

pub fn budget(limits: &Limits) -> TimeBudget {
    let overhead = limits.move_overhead;
    let mut budget = TimeBudget::default();

    if let Some(movetime) = limits.movetime {
        // A fixed think time: use all of it, no soft stop. The overhead takes at most
        // half, so short think times are not wiped out by a large overhead.
        let margin = overhead.min(movetime / 2);
        budget.hard = Some(movetime.saturating_sub(margin).max(MIN_TIME));
    }

    if let Some(clock) = &limits.clock {
        let available = clock.remaining.saturating_sub(overhead);
        let moves_to_go = clock
            .moves_to_go
            .unwrap_or(DEFAULT_MOVES_TO_GO)
            .clamp(1, 50);
        let base = available / moves_to_go + clock.increment * 3 / 4;
        let hard = (base * 3).min(available * 3 / 4).max(MIN_TIME);
        let soft = base.min(hard);
        budget.soft = Some(budget.soft.map_or(soft, |s| s.min(soft)));
        budget.hard = Some(budget.hard.map_or(hard, |h| h.min(hard)));
    }
    budget
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Clock;

    fn clock(remaining_ms: u64, inc_ms: u64, moves_to_go: Option<u32>) -> Limits {
        Limits {
            clock: Some(Clock {
                remaining: Duration::from_millis(remaining_ms),
                increment: Duration::from_millis(inc_ms),
                moves_to_go,
            }),
            move_overhead: Duration::from_millis(50),
            ..Limits::default()
        }
    }

    #[test]
    fn sudden_death_uses_a_fraction_of_the_clock() {
        let b = budget(&clock(60_000, 0, None));
        let (soft, hard) = (b.soft.unwrap(), b.hard.unwrap());
        assert!(soft >= Duration::from_millis(2_000) && soft <= Duration::from_millis(3_000));
        assert!(hard > soft && hard <= Duration::from_millis(45_000));
    }

    #[test]
    fn never_plans_more_than_the_clock_allows() {
        for remaining in [10, 100, 1_000, 10_000] {
            for moves_to_go in [None, Some(1), Some(5)] {
                let b = budget(&clock(remaining, 1_000, moves_to_go));
                let available =
                    Duration::from_millis(remaining).saturating_sub(Duration::from_millis(50));
                assert!(
                    b.hard.unwrap() <= available.max(MIN_TIME),
                    "{remaining} {moves_to_go:?}"
                );
                assert!(b.soft.unwrap() <= b.hard.unwrap());
            }
        }
    }

    #[test]
    fn movetime_is_a_hard_limit() {
        let limits = Limits {
            movetime: Some(Duration::from_millis(500)),
            move_overhead: Duration::from_millis(50),
            ..Limits::default()
        };
        assert_eq!(
            budget(&limits),
            TimeBudget {
                soft: None,
                hard: Some(Duration::from_millis(450))
            }
        );
    }

    #[test]
    fn short_movetime_survives_a_large_overhead() {
        let limits = Limits {
            movetime: Some(Duration::from_millis(50)),
            move_overhead: Duration::from_millis(100),
            ..Limits::default()
        };
        assert_eq!(budget(&limits).hard, Some(Duration::from_millis(25)));
    }

    #[test]
    fn no_time_limits_means_no_budget() {
        assert_eq!(budget(&Limits::default()), TimeBudget::default());
    }
}
