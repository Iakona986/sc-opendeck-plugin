// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Jittered exponential reconnect backoff.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::time::Instant;

/// The base delay before the first reconnect attempt (attempt 0). Each later attempt doubles it.
pub const BACKOFF_MIN: Duration = Duration::from_secs(1);

/// The largest base delay. Jitter can make the actual delay up to [`BACKOFF_JITTER`] longer.
pub const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// Jitter as a fraction of the base delay, each way.
pub const BACKOFF_JITTER: f64 = 0.2;

/// The delay before reconnect attempt `attempt`, without jitter: [`BACKOFF_MIN`] doubled `attempt`
/// times, clamped to [`BACKOFF_MAX`]. Attempt 0 gives 1 s.
pub fn backoff_base(attempt: u32) -> Duration {
    // Capping the exponent keeps the shift from overflowing; the delay is clamped long before.
    let doublings = attempt.min(30);
    let secs = BACKOFF_MIN.as_secs_f64() * f64::from(1u32 << doublings);
    Duration::from_secs_f64(secs.min(BACKOFF_MAX.as_secs_f64()))
}

/// [`backoff_base`] with random jitter of up to [`BACKOFF_JITTER`] each way.
/// The jitter bands of consecutive attempts do not overlap until the delay reaches [`BACKOFF_MAX`].
pub fn backoff_delay(attempt: u32) -> Duration {
    apply_jitter(backoff_base(attempt), jitter_unit())
}

/// The longest wait between attempts while a game launch is in progress.
pub const LAUNCH_RETRY_CAP: Duration = Duration::from_secs(2);

/// [`backoff_delay`], capped at [`LAUNCH_RETRY_CAP`] while `now` is before `fast_until`.
pub fn retry_delay(attempt: u32, now: Instant, fast_until: Option<Instant>) -> Duration {
    let delay = backoff_delay(attempt);
    match fast_until {
        Some(deadline) if now < deadline => delay.min(LAUNCH_RETRY_CAP),
        _ => delay,
    }
}

// `unit` is in `0.0..1.0`: 0.0 gives the low end of the band, 1.0 the high end.
fn apply_jitter(base: Duration, unit: f64) -> Duration {
    let scale = 1.0 - BACKOFF_JITTER + 2.0 * BACKOFF_JITTER * unit.clamp(0.0, 1.0);
    base.mul_f64(scale)
}

fn jitter_unit() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since_epoch| since_epoch.subsec_nanos());
    f64::from(nanos % 1_000_000) / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_doubles_then_clamps() {
        assert_eq!(backoff_base(0), Duration::from_secs(1));
        assert_eq!(backoff_base(1), Duration::from_secs(2));
        assert_eq!(backoff_base(2), Duration::from_secs(4));
        assert_eq!(backoff_base(3), Duration::from_secs(8));
        assert_eq!(backoff_base(4), Duration::from_secs(16));
        assert_eq!(backoff_base(5), BACKOFF_MAX);
        assert_eq!(backoff_base(50), BACKOFF_MAX);
        assert_eq!(backoff_base(u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn jitter_bands_do_not_overlap_between_consecutive_attempts() {
        for attempt in 0..5 {
            let high = apply_jitter(backoff_base(attempt), 1.0);
            let next_low = apply_jitter(backoff_base(attempt + 1), 0.0);
            assert!(
                high < next_low,
                "attempt {attempt} can outlast attempt {}: {high:?} vs {next_low:?}",
                attempt + 1
            );
        }
    }

    #[test]
    fn jitter_stays_inside_the_band() {
        for attempt in 0..8 {
            let base = backoff_base(attempt);
            for unit in [-1.0, 0.0, 0.5, 1.0, 2.0] {
                let delay = apply_jitter(base, unit);
                assert!(delay >= base.mul_f64(1.0 - BACKOFF_JITTER), "{delay:?}");
                assert!(delay <= base.mul_f64(1.0 + BACKOFF_JITTER), "{delay:?}");
            }
        }
    }

    #[test]
    fn jitter_unit_is_a_unit_interval_sample() {
        for _ in 0..64 {
            let unit = jitter_unit();
            assert!((0.0..1.0).contains(&unit), "{unit}");
        }
    }

    #[test]
    fn delays_grow_and_settle_at_the_ceiling() {
        let ceiling = BACKOFF_MAX.mul_f64(1.0 + BACKOFF_JITTER);
        let mut previous = Duration::ZERO;
        for attempt in 0..5 {
            let delay = backoff_delay(attempt);
            assert!(
                delay > previous,
                "attempt {attempt}: {delay:?} <= {previous:?}"
            );
            previous = delay;
        }
        assert!(backoff_delay(20) <= ceiling);
    }

    #[test]
    fn retries_are_capped_before_the_launch_deadline() {
        let now = Instant::now();
        let fast_until = Some(now + Duration::from_secs(60));
        for attempt in 0..10 {
            let delay = retry_delay(attempt, now, fast_until);
            assert!(delay <= LAUNCH_RETRY_CAP, "attempt {attempt}: {delay:?}");
        }
        assert!(retry_delay(0, now, fast_until) < BACKOFF_MIN.mul_f64(1.0 + BACKOFF_JITTER));
    }

    #[test]
    fn retries_follow_the_backoff_after_the_deadline() {
        let deadline = Instant::now();
        let now = deadline + Duration::from_secs(1);
        assert!(retry_delay(5, now, Some(deadline)) > LAUNCH_RETRY_CAP);
        assert!(retry_delay(5, deadline, Some(deadline)) > LAUNCH_RETRY_CAP);
    }

    #[test]
    fn no_deadline_keeps_the_backoff() {
        let delay = retry_delay(5, Instant::now(), None);
        assert!(
            delay >= BACKOFF_MAX.mul_f64(1.0 - BACKOFF_JITTER),
            "{delay:?}"
        );
    }
}
