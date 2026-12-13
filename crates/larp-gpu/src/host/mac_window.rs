//! macOS window placement. Only move the presentation window. Changing the
//! swap chain here would also require rebuilding the interpolation resources.
use super::{PerMonitorDpiAwareness, SWAPCHAIN_SIZE, WINDOWED, fit_aspect, switch_borderless};
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, IsZoomed, SW_RESTORE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOZORDER, SetWindowPos, ShowWindow,
};

#[derive(Clone, Copy)]
enum Layout {
    Left,
    Right,
    Fit,
    Original,
}

// VK_LEFT through VK_DOWN. The caller already checked for Alt and the target HWND.
pub(super) fn shortcut(hwnd: HWND, key: usize, repeated: bool) -> bool {
    let layout = match key {
        0x25 => Layout::Left,
        0x26 => Layout::Fit,
        0x27 => Layout::Right,
        0x28 => Layout::Original,
        _ => return false,
    };
    if !repeated {
        place(hwnd, layout);
    }
    true
}

/// Work area and outer frame are in monitor pixels, including on secondary
/// displays with negative origins. Fit the picture before adding the frame.
fn bounds(work: RECT, frame: (i32, i32), picture: (u32, u32), layout: Layout) -> Option<RECT> {
    let mid = work.left + (work.right - work.left) / 2;
    let (left, right) = match layout {
        Layout::Left => (work.left, mid),
        Layout::Right => (mid, work.right),
        _ => (work.left, work.right),
    };
    let (fw, fh) = frame;
    let (sw, sh) = picture;
    let width = right - left - fw;
    let height = work.bottom - work.top - fh;
    if fw < 0 || fh < 0 || width <= 0 || height <= 0 || sw == 0 || sh == 0 {
        return None;
    }
    let (w, h) = if matches!(layout, Layout::Original) && sw <= width as u32 && sh <= height as u32
    {
        (sw as i32, sh as i32)
    } else {
        let (_, _, w, h) = fit_aspect(width, height, sw, sh);
        (w, h)
    };
    let left = left + (width - w) / 2;
    let top = work.top + (height - h) / 2;
    Some(RECT {
        left,
        top,
        right: left + w + fw,
        bottom: top + h + fh,
    })
}

fn place(hwnd: HWND, layout: Layout) {
    let _dpi = PerMonitorDpiAwareness::enter();
    let packed = SWAPCHAIN_SIZE.load(Ordering::Acquire);
    let picture = ((packed >> 32) as u32, packed as u32);
    let fullscreen = WINDOWED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|w| w.hwnd == hwnd.0 as usize);
    // Moving a window can synchronously reenter its procedure. Hold no locks.
    if fullscreen {
        switch_borderless(hwnd);
    }
    // SAFETY: called by the shown window's own procedure on its owning thread.
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut outer = RECT::default();
        let mut client = RECT::default();
        if !GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .as_bool()
            || GetWindowRect(hwnd, &mut outer).is_err()
            || GetClientRect(hwnd, &mut client).is_err()
        {
            return;
        }
        let frame = (
            outer.right - outer.left - client.right,
            outer.bottom - outer.top - client.bottom,
        );
        if let Some(r) = bounds(monitor.rcWork, frame, picture, layout)
            && let Err(error) = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )
        {
            tracing::warn!(%error, "macOS window placement failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_windows_fit_with_negative_origin_and_odd_width() {
        let work = RECT {
            left: -3025,
            top: 64,
            right: 0,
            bottom: 1964,
        };
        for (layout, x) in [(Layout::Left, -3025), (Layout::Right, -1513)] {
            let r = bounds(work, (8, 40), (1920, 1080), layout).unwrap();
            assert_eq!(r.left, x);
            assert_eq!(r.right, if x == -3025 { -1513 } else { 0 });
            assert_eq!(r.bottom - r.top - 40, if x == -3025 { 846 } else { 847 });
            assert!(r.top >= work.top && r.bottom <= work.bottom);
        }
    }

    #[test]
    fn fit_and_original_keep_the_title_resolution_independent() {
        let work = RECT {
            left: 0,
            top: 64,
            right: 3024,
            bottom: 1964,
        };
        let fit = bounds(work, (0, 31), (1920, 1080), Layout::Fit).unwrap();
        assert_eq!(
            (fit.left, fit.top, fit.right, fit.bottom),
            (0, 148, 3024, 1880)
        );
        let orig = bounds(work, (0, 31), (1920, 1080), Layout::Original).unwrap();
        assert_eq!(
            (orig.left, orig.top, orig.right, orig.bottom),
            (552, 458, 2472, 1569)
        );
        assert_eq!(
            bounds(work, (0, 31), (3840, 2160), Layout::Original),
            Some(fit)
        );
        assert!(bounds(work, (0, 31), (0, 0), Layout::Fit).is_none());
        assert!(bounds(work, (0, 1900), (1920, 1080), Layout::Fit).is_none());
    }
}
