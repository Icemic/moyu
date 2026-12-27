//! Common `winit::window::Window` query, control, IME, surface, and monitor helpers.

use std::sync::Arc;
#[cfg(native)]
use std::time::Duration;

use anyhow::anyhow;
use moyu_core::core::{SurfaceMetrics, WindowSystemError, WindowSystemResult};
use moyu_core::events::SystemTheme;
use moyu_pal::config::WindowState;
#[cfg(desktop)]
use winit::dpi::{LogicalSize, Size};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::{Fullscreen, Theme, Window};

/// Query the physical dimensions and DPI scale factor of `window`.
pub fn surface_metrics(window: &Window) -> SurfaceMetrics {
    let size = window.inner_size();
    SurfaceMetrics {
        physical_width: size.width,
        physical_height: size.height,
        scale_factor: window.scale_factor(),
    }
}

/// Query the physical top-left position of `window`'s client area.
pub fn window_position(window: &Window) -> (i32, i32) {
    let position = window.inner_position().unwrap_or_default();
    (position.x, position.y)
}

/// Map a `winit` window theme to the engine's [`SystemTheme`].
pub fn from_winit_theme(theme: Theme) -> SystemTheme {
    match theme {
        Theme::Light => SystemTheme::Light,
        Theme::Dark => SystemTheme::Dark,
    }
}

/// Query the operating system theme currently reported for `window`.
pub fn window_theme(window: &Window) -> Option<SystemTheme> {
    window.theme().map(from_winit_theme)
}

/// Query the current [`WindowState`] of `window`.
pub fn window_state(window: &Window) -> WindowState {
    if window.fullscreen().is_some() {
        WindowState::Fullscreen
    } else if window.is_maximized() {
        WindowState::Maximized
    } else if let Some(true) = window.is_minimized() {
        WindowState::Minimized
    } else {
        WindowState::Idle
    }
}

/// Apply a [`WindowState`] transition onto `window`.
pub fn set_window_state(window: &Window, state: WindowState) -> WindowSystemResult<()> {
    let is_fullscreen = window.fullscreen().is_some();

    match state {
        WindowState::Idle => {
            window.set_maximized(false);
            window.set_minimized(false);
            if is_fullscreen {
                window.set_fullscreen(None);
            }
        }
        WindowState::Maximized => {
            if is_fullscreen {
                window.set_fullscreen(None);
            }
            window.set_maximized(true);
        }
        WindowState::Minimized => {
            if is_fullscreen {
                window.set_fullscreen(None);
            }
            window.set_minimized(true);
        }
        WindowState::Fullscreen => {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }

    Ok(())
}

/// Request a new logical inner size while preserving minimized, maximized, and
/// fullscreen monitor state on desktop platforms.
pub fn request_window_size(
    window: &Window,
    logical_width: f64,
    logical_height: f64,
) -> WindowSystemResult<()> {
    #[cfg(desktop)]
    {
        let window_fullscreen = window.fullscreen();
        let window_minimized = window.is_minimized();
        let window_maximized = window.is_maximized();

        if logical_width > 0.0 && logical_height > 0.0 {
            let size = Size::Logical(LogicalSize::new(logical_width, logical_height));
            let _ = window.request_inner_size(size);

            window.set_minimized(window_minimized.unwrap_or(false));
            window.set_maximized(window_maximized);

            if window_fullscreen.is_some() {
                window.set_fullscreen(None);
                window.set_fullscreen(window_fullscreen);
            }
        }

        Ok(())
    }

    #[cfg(not(desktop))]
    {
        let _ = (window, logical_width, logical_height);
        Err(WindowSystemError::Unsupported)
    }
}

/// Center `window` on its current monitor on desktop platforms.
pub fn move_to_center(window: &Window) -> WindowSystemResult<()> {
    #[cfg(desktop)]
    {
        if let Some(monitor) = window.current_monitor() {
            let monitor_size = monitor.size();
            let window_size = window.outer_size();

            window.set_outer_position(PhysicalPosition {
                x: monitor_size.width.saturating_sub(window_size.width) as f64 / 2.0
                    + monitor.position().x as f64,
                y: monitor_size.height.saturating_sub(window_size.height) as f64 / 2.0
                    + monitor.position().y as f64,
            });
        }

        Ok(())
    }

    #[cfg(not(desktop))]
    {
        let _ = window;
        Err(WindowSystemError::Unsupported)
    }
}

/// Start an interactive OS window drag on desktop platforms unless fullscreen.
pub fn start_drag_window(window: &Window) -> WindowSystemResult<()> {
    #[cfg(desktop)]
    {
        if window.fullscreen().is_some() {
            return Ok(());
        }

        window
            .drag_window()
            .map_err(|error| WindowSystemError::Platform(anyhow::Error::new(error)))
    }

    #[cfg(not(desktop))]
    {
        let _ = window;
        Err(WindowSystemError::Unsupported)
    }
}

/// Set the physical IME candidate cursor area on `window`.
pub fn set_ime_cursor_area(
    window: &Window,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> WindowSystemResult<()> {
    window.set_ime_cursor_area(
        PhysicalPosition::new(x, y),
        PhysicalSize::new(width, height),
    );
    Ok(())
}

/// Create a `wgpu::Surface` backed by `window`.
pub fn create_surface(
    window: &Arc<Window>,
    instance: &wgpu::Instance,
) -> WindowSystemResult<wgpu::Surface<'static>> {
    instance
        .create_surface(window.clone())
        .map_err(|error| WindowSystemError::Platform(anyhow!("failed to create surface: {error}")))
}

/// Compute the frame interval from `window`'s current monitor refresh rate,
/// falling back to 60 Hz when unavailable or when Windows reports 0/1 Hz.
#[cfg(native)]
pub fn monitor_frame_interval(window: &Window) -> Duration {
    let reported = window
        .current_monitor()
        .and_then(|monitor| monitor.refresh_rate_millihertz());
    frame_interval_from_millihertz(reported)
}

#[cfg(native)]
fn frame_interval_from_millihertz(reported: Option<u32>) -> Duration {
    let refresh_rate = match reported {
        // Windows reports 0 or 1 Hz for the hardware default; winit uses millihertz.
        #[cfg(windows)]
        Some(rate @ (0 | 1_000)) => {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                log::warn!("Monitor reported {rate} mHz (hardware default); using 60 Hz");
            });
            60_000
        }
        Some(rate) if rate > 0 => rate,
        _ => 60_000,
    };

    Duration::from_secs_f64(1000.0 / refresh_rate as f64)
}

#[cfg(all(test, native))]
mod tests {
    use super::*;

    fn assert_approx_hz(interval: Duration, expected_hz: f64) {
        let actual_hz = 1.0 / interval.as_secs_f64();
        assert!(
            (actual_hz - expected_hz).abs() < 0.01,
            "expected ~{expected_hz} Hz, got {actual_hz} Hz ({interval:?})"
        );
    }

    #[test]
    fn frame_interval_handles_millihertz_and_invalid_defaults() {
        assert_approx_hz(frame_interval_from_millihertz(Some(144_000)), 144.0);
        assert_approx_hz(frame_interval_from_millihertz(None), 60.0);
        assert_approx_hz(frame_interval_from_millihertz(Some(0)), 60.0);
        #[cfg(windows)]
        assert_approx_hz(frame_interval_from_millihertz(Some(1_000)), 60.0);
    }
}
