#[cfg(native)]
use crate::visible_hand::VisibleHand;
#[cfg(native)]
use std::sync::Arc;
#[cfg(native)]
use tokio::runtime::Handle;

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether fatal errors skip the modal dialog and only reach the log.
///
/// A runtime with no window has nobody to dismiss a dialog, so it turns this on
/// before anything that can fail; the process still exits with the same code.
static ERROR_DIALOGS_DISABLED: AtomicBool = AtomicBool::new(false);

/// Skip the modal dialog [`show_fatal_error_and_exit`] would show.
pub fn disable_error_dialogs() {
    ERROR_DIALOGS_DISABLED.store(true, Ordering::Relaxed);
}

/// Whether the process runs without a window, as set by [`set_headless`].
static HEADLESS: AtomicBool = AtomicBool::new(false);

/// Record that the host started the engine without a window.
pub fn set_headless(headless: bool) {
    HEADLESS.store(headless, Ordering::Relaxed);
}

/// Whether the host started the engine without a window.
pub fn is_headless() -> bool {
    HEADLESS.load(Ordering::Relaxed)
}

#[cfg(native)]
pub fn setup() -> VisibleHand<Arc<Handle>> {
    use crate::task;

    task::setup_async_runtime()
}

#[cfg(web)]
pub fn setup() {
    std::panic::set_hook(Box::new(console_error_panic_hook::hook));
    // console_error_panic_hook::set_once();
}

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(desktop)]
fn show_error_dialog(message: &str) {
    use native_dialog::{DialogBuilder, MessageLevel};

    if ERROR_DIALOGS_DISABLED.load(Ordering::Relaxed) {
        return;
    }

    if let Err(error) = DialogBuilder::message()
        .set_title("Fatal Error")
        .set_text(message)
        .set_level(MessageLevel::Error)
        .alert()
        .show()
    {
        log::error!("Failed to display the fatal error dialog: {error}");
    }
}

/// Only the windowed executable opts in, after the logger has installed its hook.
#[cfg(windows)]
pub fn install_panic_dialog_hook() {
    let log_panic = std::panic::take_hook();
    let dialog = std::sync::Once::new();
    std::panic::set_hook(Box::new(move |info| {
        log_panic(info);
        // Concurrent panics must not abort the process while the first dialog is open.
        dialog.call_once(|| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("<unnamed>");
            show_error_dialog(&format!(
                "Moyu {}\nThread: {name}\n\n{info}",
                env!("CARGO_PKG_VERSION")
            ));
        });
    }));
}

pub fn show_fatal_error_and_exit(message: &str) -> ! {
    log::error!("Fatal Error: {message}");
    #[cfg(desktop)]
    show_error_dialog(message);
    std::process::exit(1);
}
