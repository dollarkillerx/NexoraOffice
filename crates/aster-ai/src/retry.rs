//! Asking again when a provider is busy: a request that fails with 429, a
//! 5xx (529 included) or a connection reset before any of the reply
//! arrived is sent again, up to [`RetryPolicy::max_retries`] more times,
//! after 1 s, 2 s and 4 s with jitter, or after the `retry-after` the
//! server gave (at most [`RetryPolicy::max_wait`]). The agent loop never
//! asks again once part of the reply was shown, never for another 4xx, and
//! stops at once when the turn is cancelled, even during the wait.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::error::AiError;

/// How a turn asks again. The default is what the application uses; tests
/// shorten the waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// How many more times a request is sent after it failed.
    pub max_retries: u32,
    /// The wait before the first retry; each next one doubles it.
    pub base: Duration,
    /// The longest wait, a server's `retry-after` included.
    pub max_wait: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base: Duration::from_secs(1),
            max_wait: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// Never ask again.
    pub fn none() -> Self {
        Self {
            max_retries: 0,
            ..Self::default()
        }
    }

    /// How long to wait before retry number `retry` (1 for the first) after
    /// `error`, with `jitter` in `0.0..1.0`. The server's `retry-after`
    /// wins, kept to [`Self::max_wait`]; otherwise the wait doubles from
    /// [`Self::base`] and varies by a quarter either way.
    pub fn wait_for(&self, error: &AiError, retry: u32, jitter: f64) -> Duration {
        if let Some(seconds) = error.retry_after() {
            return Duration::from_secs(seconds).min(self.max_wait);
        }
        let doubled = self
            .base
            .saturating_mul(1 << retry.saturating_sub(1).min(16));
        let factor = 0.75 + 0.5 * jitter.clamp(0.0, 1.0);
        doubled.mul_f64(factor).min(self.max_wait)
    }
}

/// A number in `0.0..1.0` that differs from call to call; the clock and a
/// counter, mixed. It spreads retries out, nothing more.
pub(crate) fn jitter() -> f64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| u64::from(elapsed.subsec_nanos()));
    let mut x = nanos ^ COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Wait for `duration`, looking at `cancel` every few milliseconds:
/// [`AiError::Cancelled`] as soon as it is set.
pub(crate) fn sleep(duration: Duration, cancel: &AtomicBool) -> Result<(), AiError> {
    let end = Instant::now() + duration;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy(retry_after: Option<u64>) -> AiError {
        AiError::Server {
            status: 529,
            message: String::new(),
            retry_after,
        }
    }

    #[test]
    fn the_wait_doubles_with_jitter_and_follows_the_server() {
        let policy = RetryPolicy::default();
        let error = busy(None);
        for (retry, nominal) in [(1, 1.0), (2, 2.0), (3, 4.0)] {
            for jitter in [0.0, 0.5, 0.999] {
                let wait = policy.wait_for(&error, retry, jitter).as_secs_f64();
                assert!(
                    (nominal * 0.75..=nominal * 1.25).contains(&wait),
                    "{retry} {jitter} {wait}"
                );
            }
        }
        assert_eq!(
            policy.wait_for(&busy(Some(5)), 1, 0.3),
            Duration::from_secs(5)
        );
        // The server's wish is kept to the cap, and 0 means at once.
        assert_eq!(
            policy.wait_for(&busy(Some(3600)), 1, 0.3),
            Duration::from_secs(60)
        );
        assert_eq!(policy.wait_for(&busy(Some(0)), 1, 0.3), Duration::ZERO);
        let limited = AiError::RateLimited {
            status: 429,
            message: String::new(),
            retry_after: Some(2),
        };
        assert_eq!(policy.wait_for(&limited, 3, 0.3), Duration::from_secs(2));
        // A huge retry number does not overflow.
        assert!(policy.wait_for(&error, u32::MAX, 0.5) <= policy.max_wait);
    }

    #[test]
    fn jitter_stays_in_range_and_varies() {
        let values: Vec<f64> = (0..50).map(|_| jitter()).collect();
        assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
        assert!(values.windows(2).any(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn a_wait_ends_at_once_when_cancelled() {
        let cancel = AtomicBool::new(false);
        assert!(sleep(Duration::from_millis(30), &cancel).is_ok());
        cancel.store(true, Ordering::Relaxed);
        let start = Instant::now();
        assert_eq!(
            sleep(Duration::from_secs(30), &cancel),
            Err(AiError::Cancelled)
        );
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
