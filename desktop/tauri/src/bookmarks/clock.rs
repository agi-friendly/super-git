use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(super) const TTL_MS: u64 = 86_400_000;
// Leave room for the full lifetime within a four-digit UTC year, including in the UI.
pub(super) const LAST_UTC_MS: u64 = 253_402_300_799_999;
const MAX_MS: u64 = LAST_UTC_MS - TTL_MS;
const INVALID: &str = "Cannot verify bookmark time. Check the system clock.";

#[derive(Clone, Default)]
pub(crate) struct Clock {
    last: Option<Instant>,
    high_water_ms: u64,
    effective: Duration,
}

pub(crate) struct Sample {
    /// Compare against the original expiry. An elapsed-time estimate can lead wall time.
    pub(super) now_ms: u64,
    /// Persist only observed UTC milliseconds to avoid false rollback after a restart.
    pub(super) high_water_ms: u64,
    pub(super) rollback: bool,
}

impl Clock {
    pub(crate) fn observe(&mut self, previous_ms: u64) -> Result<Sample, String> {
        // End the interval after reading UTC so a pause between reads isn't
        // counted in wall time now and again in the next elapsed interval.
        let wall_ms = utc_ms(SystemTime::now())?;
        let tick = Instant::now();
        let elapsed = match self.last {
            Some(last) => tick.checked_duration_since(last).ok_or(INVALID)?,
            None => Duration::ZERO,
        };
        let sample = self.sample(previous_ms, wall_ms, elapsed)?;
        self.last = Some(tick);
        Ok(sample)
    }

    fn sample(
        &mut self,
        previous_ms: u64,
        wall_ms: u64,
        elapsed: Duration,
    ) -> Result<Sample, String> {
        let prior = self.high_water_ms.max(previous_ms);
        let high_water_ms = wall_ms.max(prior);
        // Suspension can advance only wall time. Keep sub-ms elapsed time across
        // frequent reads so a stationary wall clock cannot renew a bookmark.
        let effective = self
            .effective
            .checked_add(elapsed)
            .ok_or(INVALID)?
            .max(Duration::from_millis(high_water_ms));
        let now_ms = effective.as_millis();
        if wall_ms == 0 || now_ms > u128::from(MAX_MS) {
            return Err(INVALID.into());
        }
        self.high_water_ms = high_water_ms;
        self.effective = effective;
        Ok(Sample {
            now_ms: now_ms as u64,
            high_water_ms,
            rollback: wall_ms < prior,
        })
    }

    /// Tests supply the milliseconds since the preceding observation, zero on startup.
    #[cfg(test)]
    pub(super) fn sample_for_test(
        &mut self,
        previous_ms: u64,
        wall_ms: u64,
        elapsed_ms: u64,
    ) -> Result<Sample, String> {
        self.sample(previous_ms, wall_ms, Duration::from_millis(elapsed_ms))
    }
}

fn utc_ms(time: SystemTime) -> Result<u64, String> {
    let elapsed = time.duration_since(UNIX_EPOCH).map_err(|_| INVALID)?;
    u64::try_from(elapsed.as_millis()).map_err(|_| INVALID.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_700_000_000_000;

    #[test]
    fn stationary_wall_expires_at_24_hours_without_false_rollback() {
        let mut clock = Clock::default();
        let first = clock.sample_for_test(0, START, 0).unwrap();
        let expires = first.high_water_ms + TTL_MS;
        let before = clock.sample_for_test(START, START, 86_399_999).unwrap();
        assert_eq!(before.now_ms, expires - 1);
        for _ in 0..2 {
            let sample = clock
                .sample(START, START, Duration::from_micros(500))
                .unwrap();
            assert!(!sample.rollback);
            assert_eq!(sample.high_water_ms, START);
        }
        let at = clock.sample_for_test(START, START, 0).unwrap();
        assert_eq!(at.now_ms, expires);
        assert!(!at.rollback);
    }

    #[test]
    fn suspension_and_restart_do_not_restart_the_lifetime() {
        let mut clock = Clock::default();
        clock.sample_for_test(0, START, 0).unwrap();
        let resumed = clock.sample_for_test(START, START + TTL_MS - 1, 1).unwrap();
        assert_eq!(resumed.now_ms, START + TTL_MS - 1);
        let at = Clock::default()
            .sample_for_test(resumed.high_water_ms, START + TTL_MS, 0)
            .unwrap();
        assert_eq!(at.now_ms, START + TTL_MS);
        assert!(!at.rollback);
    }

    #[test]
    fn rollback_checks_both_persisted_and_in_process_wall_observations() {
        let mut clock = Clock::default();
        let restart = clock.sample_for_test(START, START - 1, 0).unwrap();
        assert!(restart.rollback);
        assert_eq!(restart.high_water_ms, START);
        assert_eq!(restart.now_ms, START);
        let newer = clock.sample_for_test(START, START + 10, 1).unwrap();
        assert!(!newer.rollback);
        let backwards = clock.sample_for_test(START, START + 9, 1).unwrap();
        assert!(backwards.rollback);
        assert_eq!(backwards.high_water_ms, START + 10);
        assert_eq!(backwards.now_ms, newer.now_ms + 1);
    }

    #[test]
    fn invalid_or_overflowing_samples_do_not_poison_the_last_observation() {
        assert!(utc_ms(UNIX_EPOCH - Duration::from_secs(1)).is_err());
        let mut clock = Clock::default();
        clock.sample_for_test(0, START, 0).unwrap();
        assert!(clock.sample_for_test(0, 0, 1).is_err());
        assert!(clock.sample_for_test(u64::MAX, START, 1).is_err());
        assert!(clock.sample_for_test(0, MAX_MS + 1, 1).is_err());
        assert!(clock.sample_for_test(0, START, u64::MAX).is_err());
        assert!(clock.sample(0, START, Duration::MAX).is_err());
        let valid = clock.sample_for_test(0, START, 1).unwrap();
        assert!(!valid.rollback);
        assert_eq!(valid.now_ms, START + 1);
    }
}
