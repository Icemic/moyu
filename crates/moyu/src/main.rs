#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod entry;
#[cfg(native)]
mod mimalloc;
mod winit_window_system;

#[cfg(desktop)]
mod headless;

#[cfg(desktop)]
fn main() {
    let headless = std::env::args_os().any(|arg| arg == "--headless");
    moyu_pal::logger::setup(moyu_debugger::create_logger);

    // Install the executable's panic handler before Tokio starts any worker threads.
    #[cfg(all(windows, not(debug_assertions)))]
    if !headless {
        moyu_pal::platform::install_panic_dialog_hook();
    }

    run(headless);
}

#[cfg(desktop)]
#[tokio::main]
async fn run(headless: bool) {
    if headless {
        headless::run().await;
        return;
    }

    moyu_pal::config::setup().await;

    let steam_plugin = if let Some(steam) = &moyu_pal::config::get_engine_config().steam {
        if steam.restart_through_client {
            log::info!("Checking whether Steam needs to restart the game");
            match moyu_steam::restart_app_if_necessary(steam.app_id) {
                Ok(true) => {
                    log::info!("Steam requested a restart; exiting the current process");
                    return;
                }
                Ok(false) => {}
                Err(()) if steam.required => {
                    moyu_pal::platform::show_fatal_error_and_exit(
                        "Steam API library is required but could not be loaded.",
                    );
                }
                Err(()) => {
                    log::warn!("Steam API library could not be loaded; continuing without restart");
                }
            }
        }

        // We have to init steam plugin here because Valve requires the Steam DLL to be initialized before
        // creating a window or initializing graphics.
        log::info!("Initializing Steam");
        match moyu_steam::SteamPlugin::new(steam.app_id) {
            Ok(plugin) => Some(plugin),
            Err(error) if steam.required => {
                moyu_pal::platform::show_fatal_error_and_exit(&format!(
                    "Failed to initialize Steam: {error}"
                ));
            }
            Err(error) => {
                log::warn!("Failed to initialize Steam: {error}");
                None
            }
        }
    } else {
        None
    };

    #[cfg(debug_assertions)]
    log::debug!("Environtment: {:#?}", moyu_pal::config::get_engine_config());

    let event_loop = winit_window_system::create_eventloop();

    entry::main_entry(event_loop, steam_plugin).await;
}

#[cfg(any(android, web))]
fn main() {
    // Adds this function only to avoid the warning of "`main` function not found"
}
