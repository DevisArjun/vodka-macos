use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Report,
    Watchdog,
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(
        || match std::env::var("LARP_CARD_WAIT").as_deref().map(str::trim) {
            Ok("0" | "off") => Mode::Off,
            Ok("report") => Mode::Report,
            _ => Mode::Watchdog,
        },
    )
}

fn bound() -> Option<Duration> {
    static SECONDS: OnceLock<u64> = OnceLock::new();
    let seconds = *SECONDS.get_or_init(|| {
        std::env::var("LARP_CARD_WAIT_BOUND_S")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(30)
    });
    (seconds != 0).then(|| Duration::from_secs(seconds))
}

fn relay_complete((queue, target): (usize, u64), completed: [u64; 2]) -> bool {
    // A removed device can return UINT64_MAX instead of a valid fence.
    !completed.contains(&u64::MAX) && completed[queue] >= target
}

#[derive(Clone, Copy)]
pub(super) enum Target<'a> {
    // The relay always checks both queues again before retiring work.
    Relay(usize, u64),
    // A synchronous wait returns directly to the code reading or resetting
    // a buffer. Its auto-reset event can still belong to an earlier signal.
    Direct(&'a ID3D12Fence, u64),
}

#[derive(Debug, PartialEq)]
enum Progress {
    Pending,
    Ready,
    Removed,
}

fn progress(completed: u64, target: u64) -> Progress {
    match completed {
        u64::MAX => Progress::Removed,
        n if n >= target => Progress::Ready,
        _ => Progress::Pending,
    }
}

/// Waits in one-second slices so removal and a stuck GPU are recognized
/// before the title's own watchdog times out.
pub(super) fn wait(event: HANDLE, what: &str, target: Target<'_>, on_slow: impl FnOnce()) {
    let mode = mode();
    let start = Instant::now();
    let bound = bound();
    let mut on_slow = Some(on_slow);
    let mut last_progress = None;
    let mac_watchdog = mode == Mode::Watchdog && larp_core::host::on_macos();
    loop {
        let slice = if mode == Mode::Watchdog {
            1000
        } else {
            INFINITE
        };
        // SAFETY: the caller owns this event for the duration of the wait.
        let result = unsafe { WaitForSingleObject(event, slice) };
        if result != WAIT_OBJECT_0 && result != WAIT_TIMEOUT {
            super::fail(format_args!(
                "card wait for {what} failed ({:#x})",
                result.0
            ));
        }
        let reached = match target {
            Target::Direct(fence, value) if mac_watchdog => {
                // SAFETY: the caller retains this fence until we return.
                match progress(unsafe { fence.GetCompletedValue() }, value) {
                    Progress::Removed => super::fail(format_args!("device removed while waiting for {what}")),
                    Progress::Ready => true,
                    Progress::Pending => false,
                }
            }
            _ => result == WAIT_OBJECT_0,
        };
        if reached {
            let elapsed = start.elapsed();
            if elapsed >= Duration::from_secs(1) {
                tracing::warn!(what, ms = elapsed.as_millis() as u64, "card wait ended");
            }
            return;
        }
        // SAFETY: a plain query on the live device.
        if let Some(host) = super::host()
            && unsafe { host.device.GetDeviceRemovedReason() }.is_err()
        {
            super::fail(format_args!(
                "host GPU device removed while waiting for {what}"
            ));
        }
        let elapsed = start.elapsed();
        // The relay always rechecks the line against both queue fences on
        // wake, so a late event cannot retire an unfinished flight. Only
        // query after a timed-out slice, never poll during normal frames.
        if let Target::Relay(queue, target) = target
            && mac_watchdog
            && let Some(host) = super::host()
        {
            // SAFETY: the relay waits on this host's live queue fences.
            let completed = host.fences.each_ref().map(|f| unsafe { f.GetCompletedValue() });
            if relay_complete((queue, target), completed) {
                tracing::warn!(queue, target, ?completed, "relay fence reached despite event timeout");
                return;
            }
            // No submission locks here. A stalled driver may hold them.
            // SAFETY: same live host as the graphics and compute fences.
            let (copies, tiles) = unsafe {
                (host.copy_fence.GetCompletedValue(), host.tiles_fence.GetCompletedValue())
            };
            let copy_sent = host.copy_sent.load(std::sync::atomic::Ordering::Acquire);
            let tiles_sent = host.tiles_sent.load(std::sync::atomic::Ordering::Relaxed);
            let progress = (completed, copies, copy_sent, tiles, tiles_sent);
            if last_progress != Some(progress) {
                tracing::warn!(queue, target, ?completed, copies, copy_sent, tiles, tiles_sent, "relay still waiting for GPU fence");
                last_progress = Some(progress);
            }
        }
        if bound.is_some_and(|bound| elapsed >= bound) {
            let context = format!(
                "card wait for {what} exceeded LARP_CARD_WAIT_BOUND_S after {} s, submissions started {}, finished {}",
                elapsed.as_secs(),
                super::started(),
                super::finished(),
            );
            crate::stall::say(&context);
            super::fail(format_args!("{context}"));
        }
        if elapsed >= Duration::from_secs(5)
            && let Some(on_slow) = on_slow.take()
        {
            on_slow();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Progress, progress, relay_complete};

    #[test]
    fn direct_readback_requires_a_real_completion() {
        assert_eq!(progress(9, 10), Progress::Pending);
        assert_eq!(progress(10, 10), Progress::Ready);
        assert_eq!(progress(11, 10), Progress::Ready);
        assert_eq!(progress(u64::MAX, 10), Progress::Removed);
    }

    #[test]
    fn relay_only_recovers_on_its_own_completed_fence() {
        assert!(!relay_complete((0, 10), [9, 12]));
        assert!(!relay_complete((1, 10), [14, 9]));
        assert!(relay_complete((0, 10), [10, 9]));
        assert!(relay_complete((1, 10), [9, 11]));
        assert!(!relay_complete((0, 10), [u64::MAX, 0]));
        assert!(!relay_complete((0, 10), [10, u64::MAX]));
    }
}
