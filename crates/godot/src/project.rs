//! Project-wide source directory, editor-only entry override and deployed location.

use std::path::PathBuf;

use godot::classes::{Os, ProjectSettings};
use godot::prelude::*;

pub const DIRECTORY_SETTING: &str = "moyu/general/project_directory";
pub const DEFAULT_DIRECTORY: &str = "res://moyu-project";
pub const EXPORTED_DIRECTORY: &str = "moyu-project";

/// Editor runs and exports must agree even when Godot omits the default from project.godot.
pub fn source_directory() -> Result<PathBuf, String> {
    let settings = ProjectSettings::singleton();
    let directory = settings
        .get_setting_ex(DIRECTORY_SETTING)
        .default_value(&DEFAULT_DIRECTORY.to_variant())
        .done()
        .try_to::<GString>()
        .map_err(|_| format!("{DIRECTORY_SETTING} must be a directory path"))?;
    if directory.is_empty() {
        return Err(format!("{DIRECTORY_SETTING} is empty"));
    }
    Ok(PathBuf::from(
        settings.globalize_path(&directory).to_string(),
    ))
}

pub fn resolve_entry(debug_path: &GString) -> Result<String, String> {
    let os = Os::singleton();
    // Both debug and release templates use the deployed files, never a scene's dev URL.
    let directory = if !os.has_feature("editor") {
        let executable = PathBuf::from(os.get_executable_path().to_string());
        executable
            .parent()
            .ok_or("cannot locate the exported game directory")?
            .join(EXPORTED_DIRECTORY)
    } else if debug_path.is_empty() {
        source_directory()?
    } else {
        let entry = debug_path.to_string();
        if entry.starts_with("http://") || entry.starts_with("https://") {
            return Ok(entry);
        }
        let path = if entry.starts_with("res://") {
            PathBuf::from(
                ProjectSettings::singleton()
                    .globalize_path(debug_path)
                    .to_string(),
            )
        } else {
            PathBuf::from(entry)
        };
        if !path.is_dir() {
            return Ok(path.to_string_lossy().into_owned());
        }
        path
    };
    Ok(directory.join("index.json").to_string_lossy().into_owned())
}
