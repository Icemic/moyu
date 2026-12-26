//! Native window handle extraction and Windows DWM chrome helpers.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Extract a platform window identifier (`HWND` on Windows, X11 window ID on Linux)
/// suitable for embedding native video surfaces such as `libmpv`.
#[allow(dead_code)]
pub(crate) fn extract_native_wid(window: &Window) -> Option<i64> {
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as i64),
        RawWindowHandle::Xlib(xlib) => Some(xlib.window as i64),
        RawWindowHandle::Xcb(xcb) => Some(xcb.window.get() as i64),
        _ => None,
    }
}

#[cfg(windows)]
fn win32_hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    let wid = extract_native_wid(window)?;
    Some(windows::Win32::Foundation::HWND(
        wid as *mut std::ffi::c_void,
    ))
}

/// Request native Windows 11 DWM rounded corners on frameless windows.
/// Silently ignored on Windows 10 and non-Windows platforms.
#[cfg(windows)]
pub(crate) fn apply_win11_window_corners(window: &Window, rounded: bool) {
    use windows::Win32::Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    if let Some(hwnd) = win32_hwnd(window) {
        let pref: DWM_WINDOW_CORNER_PREFERENCE = if rounded {
            DWMWCP_ROUND
        } else {
            DWMWCP_DONOTROUND
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const pref).cast(),
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn apply_win11_window_corners(_window: &Window, _rounded: bool) {}

/// Re-assert DWM alpha-blending transparency using an empty blur region on frameless
/// Vulkan windows. Intentionally avoids `WS_EX_NOREDIRECTIONBITMAP`, which causes DWM
/// to discard Vulkan `VK_KHR_win32_surface` + `PreMultiplied` composition.
#[cfg(windows)]
pub(crate) fn apply_win11_overlay_transparency(window: &Window) {
    use windows::Win32::Graphics::Dwm::{
        DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};

    if let Some(hwnd) = win32_hwnd(window) {
        unsafe {
            let region = CreateRectRgn(0, 0, -1, -1);
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: true.into(),
                hRgnBlur: region,
                fTransitionOnMaximized: false.into(),
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
            if !region.is_invalid() {
                let _ = DeleteObject(region.into());
            }
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn apply_win11_overlay_transparency(_window: &Window) {}

/// Align the owned overlay window directly over the host window's client area via
/// `SetWindowPos`. Returns `false` if alignment fell back or is unsupported.
#[cfg(windows)]
pub(crate) fn sync_overlay_pos(host: &Window, overlay: &Window) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos,
    };

    let size = host.inner_size();
    if let (Some(overlay_hwnd), Ok(pos)) = (win32_hwnd(overlay), host.inner_position()) {
        unsafe {
            let _ = SetWindowPos(
                overlay_hwnd,
                None,
                pos.x,
                pos.y,
                size.width as i32,
                size.height as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
        return true;
    }

    false
}

#[cfg(not(windows))]
pub(crate) fn sync_overlay_pos(_host: &Window, _overlay: &Window) -> bool {
    false
}
