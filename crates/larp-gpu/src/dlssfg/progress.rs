//! Opt-in check for ignored Metal submissions. The graphics fence can keep
//! advancing after the driver stops running command lists. Piggyback one
//! word on an existing list and read it only after that list retires.
//! This tests command execution, not what reached the display.

use super::{Duration, Host, ID3D12GraphicsCommandList, ID3D12Resource, Instant, on_macos};
use crate::hostmem::Pool;

const PERIOD: Duration = Duration::from_millis(500);
const GOOD: u8 = 4;
const STALE: u8 = 6;
const WORD: u64 = 4;

#[derive(Default)]
struct History {
    good: u8,
    stale: u8,
    last: Option<u32>,
}

impl History {
    // Only count an unchanged, previously verified word. Unavailable
    // readbacks, changing garbage and a slow fence cannot trip this check.
    fn observe(&mut self, expected: u32, actual: u32) -> bool {
        if actual == expected {
            self.last = Some(actual);
            self.good = self.good.saturating_add(1);
            self.stale = 0;
        } else if self.good >= GOOD && self.last == Some(actual) {
            self.stale = self.stale.saturating_add(1);
            return self.stale == STALE;
        } else {
            *self = Self::default();
        }
        false
    }
}

pub(super) struct Probe {
    table: ID3D12Resource,
    back: ID3D12Resource,
    index: u8,
    next: Instant,
    pending: Option<u64>,
    history: History,
}

fn marker(index: u8) -> u32 {
    0x4d54_4c00 | u32::from(index)
}

impl Probe {
    pub(super) fn enabled(host: &Host) -> Option<Self> {
        if !on_macos()
            || std::env::var("D3DM_MTL4").as_deref() != Ok("1")
            || std::env::var("LARP_MACOS_GPU_PROGRESS").as_deref() != Ok("1")
        {
            return None;
        }
        let probe = Self::new(host);
        if probe.is_none() {
            tracing::warn!("Metal progress probe unavailable");
        }
        probe
    }

    fn new(host: &Host) -> Option<Self> {
        let back = host.read_back_buffer(Pool::Diagnostics, WORD)?;
        let (table, data) = host.upload_buffer(Pool::Diagnostics, 256 * WORD)?;
        // SAFETY: fresh, mapped upload. A distinct immutable word per
        // index, so even a late GPU read sees the original submission.
        unsafe {
            for index in 0..=u8::MAX {
                data.cast::<u32>()
                    .add(index as usize)
                    .write_unaligned(marker(index));
            }
            table.Unmap(0, None);
        }
        Some(Self {
            table,
            back,
            index: 0,
            next: Instant::now(),
            pending: None,
            history: History::default(),
        })
    }

    pub(super) fn record(&self, list: &ID3D12GraphicsCommandList) -> bool {
        if self.pending.is_some() || Instant::now() < self.next {
            return false;
        }
        // SAFETY: the list is open. Presenting owns both buffers until
        // its fence retires. Only one write may be outstanding.
        unsafe {
            list.CopyBufferRegion(
                &self.back,
                0,
                &self.table,
                u64::from(self.index) * WORD,
                WORD,
            );
        }
        true
    }

    // A failed Close must not arm a marker on an unrelated later list.
    pub(super) fn submitted(&mut self, fence: u64) {
        self.pending = Some(fence);
        self.next = Instant::now() + PERIOD;
    }

    pub(super) fn reap(&mut self, finished: u64) -> bool {
        let Some(sent) = self.pending else {
            return true;
        };
        if finished < sent {
            return true;
        }
        self.pending = None;
        let mut ptr = std::ptr::null_mut();
        // SAFETY: the covering fence retired. No writer can reuse this
        // word until the next record under the same presentation lock.
        let actual = unsafe {
            if self.back.Map(0, None, Some(&mut ptr)).is_err() || ptr.is_null() {
                tracing::warn!("Metal progress probe stopped after unavailable readback");
                return false;
            }
            let word = ptr.cast::<u32>().read_unaligned();
            self.back.Unmap(0, None);
            word
        };
        let expected = marker(self.index);
        self.index = self.index.wrapping_add(1);
        if self.history.observe(expected, actual) {
            tracing::error!(
                sent,
                finished,
                expected,
                actual,
                "Metal progress probe: repeated stale GPU writes"
            );
            return false;
        }
        if self.history.good == GOOD && self.history.stale == 0 {
            tracing::info!("Metal progress probe verified graphics queue writes");
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unchanged_verified_marker_counts() {
        let mut h = History::default();
        for i in 1..=20 {
            assert!(!h.observe(i, 0));
        }
        for i in 1..=4 {
            assert!(!h.observe(i, i));
        }
        for i in 5..10 {
            assert!(!h.observe(i, 4));
        }
        assert!(!h.observe(10, 10));
        assert!(!h.observe(11, 4));
        for i in 12..=20 {
            assert!(!h.observe(i, 4));
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn completed_lists_with_and_without_writes() {
        use super::super::{
            D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, ID3D12CommandAllocator,
            ID3D12Fence,
        };
        let host = crate::host::host().expect("D3D12");
        let mut probe = Probe::new(host).unwrap();
        probe.index = 254;
        let device = &host.device;
        // SAFETY: each list retires before reset. Omit the marker on
        // otherwise healthy lists to simulate ignored commands safely.
        unsafe {
            let alloc: ID3D12CommandAllocator = device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .unwrap();
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let total = u64::from(GOOD + STALE);
            for n in 1..=total {
                if n > 1 {
                    alloc.Reset().unwrap();
                    list.Reset(&alloc, None).unwrap();
                }
                probe.next = Instant::now();
                if n <= u64::from(GOOD) {
                    assert!(probe.record(&list));
                }
                list.Close().unwrap();
                host.run_own(&list, &fence, n).unwrap();
                probe.submitted(n);
                assert!(probe.reap(n - 1));
                assert_eq!(probe.pending, Some(n));
                let start = Instant::now();
                while fence.GetCompletedValue() < n {
                    assert!(start.elapsed() < Duration::from_secs(10));
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert_eq!(fence.GetCompletedValue(), n);
                assert_eq!(probe.reap(n), n != total);
                assert_eq!(probe.pending, None);
                assert_eq!(u64::from(probe.history.good), n.min(u64::from(GOOD)));
            }
        }
    }
}
