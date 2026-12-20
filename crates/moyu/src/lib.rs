mod entry;
#[cfg(native)]
mod mimalloc;
mod winit_window_system;

#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

#[allow(dead_code)]
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
#[tokio::main]
async fn android_main(app: AndroidApp) {
    moyu_pal::logger::setup(moyu_debugger::create_logger, false);
    let _android_app_handle = moyu_pal::platform::setup_android(&app);
    moyu_pal::config::setup().await;

    let event_loop = winit_window_system::create_eventloop(app);
    entry::main_entry(event_loop).await;
}

#[cfg(web)]
#[cfg_attr(web, wasm_bindgen::prelude::wasm_bindgen)]
pub async fn moyu_init(element_id: &str, config: Option<wasm_bindgen::JsValue>) {
    moyu_pal::logger::setup(moyu_debugger::create_logger, false);

    if let Some(config) = config
        && config.is_object()
    {
        moyu_pal::config::setup_with_wasm_config(config);
    } else {
        moyu_pal::config::setup().await;
    }

    let event_loop = winit_window_system::create_eventloop();
    entry::main_entry(event_loop, element_id).await;
}
