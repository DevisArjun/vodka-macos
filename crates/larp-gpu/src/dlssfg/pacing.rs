//! Timing for the swap chain driven by the frame generator.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("LARP_MACOS_PACING").as_deref() != Ok("0"))
}

/// On Mac 2x, move the estimate only as far as the last two samples agree.
/// A single stall otherwise delays the next real picture and leaves almost
/// no time before the following generated picture. Keep the original
/// smoothing and bounds for sustained changes in scene cost.
pub(super) fn estimate(interval: Duration, previous: Duration, step: Duration, robust: bool) -> Duration {
    let sample = if robust {
        step.clamp(interval.min(previous), interval.max(previous))
    } else {
        step
    };
    (interval + sample.clamp(Duration::from_millis(4), Duration::from_millis(100))) / 2
}

/// Successful Present returns, serialized by the presenter's existing lock.
/// These measure submission spacing, independent of the display refresh.
#[derive(Default)]
pub(super) struct Cadence {
    generated: Option<Instant>,
    real: Option<Instant>,
    pairs: u32,
    total: Duration,
    worst: Duration,
}

impl Cadence {
    pub(super) fn disconnect(&mut self) {
        self.generated = None;
        self.real = None;
    }

    pub(super) fn record(&mut self, now: Instant, generated: bool) {
        if !generated {
            if self.real.replace(now).is_some() {
                self.disconnect();
            }
            return;
        }
        let (Some(start), Some(real)) = (self.generated.replace(now), self.real.take()) else {
            return;
        };
        // Each real picture is scheduled halfway to the next generated one.
        // Count only complete generated -> real -> generated sequences.
        let error = (real - start).abs_diff(now - real) / 2;
        self.pairs += 1;
        self.total += error;
        self.worst = self.worst.max(error);
        if self.pairs == 120 {
            tracing::info!(
                pairs = self.pairs,
                mean_midpoint_us = (self.total / self.pairs).as_micros() as u64,
                worst_midpoint_us = self.worst.as_micros() as u64,
                robust = enabled(),
                "macOS 2x Present spacing"
            );
            self.pairs = 0;
            self.total = Duration::ZERO;
            self.worst = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn one_long_frame_does_not_bunch_the_following_pair() {
        let stall = Duration::from_micros(186_500);
        assert_eq!(estimate(ms(40), ms(40), stall, false) / 2, ms(35));
        let after = estimate(ms(40), ms(40), stall, true);
        assert_eq!(after / 2, ms(20));
        assert_eq!(estimate(after, stall, ms(40), true) / 2, ms(20));
        assert_eq!(estimate(ms(40), ms(40), ms(8), true), ms(40));
    }

    #[test]
    fn tracks_sustained_changes_in_both_directions() {
        let mut interval = ms(40);
        let mut last = interval;
        for target in [ms(60), ms(33)] {
            for _ in 0..8 {
                interval = estimate(interval, last, target, true);
                last = target;
            }
            assert!(interval.abs_diff(target) < ms(1));
        }
    }

    #[test]
    fn spacing_requires_adjacent_successful_pairs() {
        let mut cadence = Cadence::default();
        let start = Instant::now();
        for (t, generated) in [(0, true), (20, false), (40, true), (75, false), (80, true)] {
            cadence.record(start + ms(t), generated);
        }
        assert_eq!(cadence.pairs, 2);
        assert_eq!(cadence.total, ms(15));
        assert_eq!(cadence.worst, ms(15));
        cadence.record(start + ms(100), false);
        cadence.disconnect();
        for (t, generated) in [(120, true), (140, false), (160, false), (180, true), (200, true)] {
            cadence.record(start + ms(t), generated);
        }
        assert_eq!(cadence.pairs, 2);
    }
}
