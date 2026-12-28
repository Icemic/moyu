use std::path::PathBuf;

use url::Url;

use crate::config::get_engine_config;
use crate::visible_hand::InvisibleHand;

pub fn entry_dir() -> Url {
    let entry_dir = get_engine_config().entry.as_ref().unwrap();
    parse_entry_dir(entry_dir)
}

pub fn assets_dir() -> Url {
    entry_dir().join("assets/").unwrap()
}

/// Writable data directory an embedding application has chosen, if any.
static APPDATA_ROOT: InvisibleHand<PathBuf> = InvisibleHand::new();

/// Point the engine's writable data directory at an explicit location.
///
/// The engine keeps saves and global data in a per-user directory it derives from the
/// application name (`%APPDATA%/<app>` on Windows and the equivalents elsewhere). An
/// embedding application with its own convention for user data — Godot's `user://`, a
/// sandbox directory — installs the location here before the engine starts, and every
/// read and write of engine data lands there instead.
pub fn set_appdata_root(root: impl Into<PathBuf>) -> anyhow::Result<()> {
    APPDATA_ROOT.set(root.into())
}

pub fn appdata_dir() -> PathBuf {
    if let Some(root) = APPDATA_ROOT.try_get() {
        std::fs::create_dir_all(root).unwrap();
        return root.clone();
    }

    let app_name = &get_engine_config().app_name;
    #[cfg(desktop)]
    {
        if let Some(mut appdata_dir) = dirs::data_dir() {
            appdata_dir.push(app_name);
            // equals to `mkdir -p`
            std::fs::create_dir_all(&appdata_dir).unwrap();
            return appdata_dir;
        };
    }

    #[cfg(web)]
    {
        use std::str::FromStr;
        return PathBuf::from_str("moyu").unwrap().join(app_name);
    }

    #[cfg(android)]
    {
        use crate::platform::get_android_app;
        if let Some(external_data_path) = get_android_app().external_data_path() {
            let appdata_dir = external_data_path.join("files");
            std::fs::create_dir_all(&appdata_dir).unwrap();
            return appdata_dir;
        }
    }

    unimplemented!("appdata_dir is to be implemented in this platform.");
}

pub(crate) fn parse_entry_dir(entry_dir: &String) -> Url {
    if entry_dir.starts_with("http://")
        || entry_dir.starts_with("https://")
        || entry_dir.starts_with("file://")
    {
        return Url::parse(entry_dir).unwrap();
    }

    #[cfg(target_os = "android")]
    if !entry_dir.contains("://") {
        let local_path = Url::parse("file:///android_asset/").unwrap();
        return local_path.join(entry_dir).unwrap();
    }

    #[cfg(all(native, not(target_os = "android")))]
    if !entry_dir.contains("://") {
        let local_path = std::env::current_dir().unwrap();
        let local_path = local_path.join(entry_dir);
        if local_path.is_dir() {
            return Url::from_directory_path(&local_path).unwrap();
        } else {
            return Url::from_file_path(&local_path).unwrap();
        }
    }

    #[cfg(web)]
    if !entry_dir.contains("://") {
        let local_path = web_sys::window().unwrap().location().href().unwrap();
        return Url::parse(&local_path).unwrap().join(entry_dir).unwrap();
    }

    unimplemented!("unsupported entry '{}'.", entry_dir);
}
