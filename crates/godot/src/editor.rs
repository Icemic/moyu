//! Register the project setting and deploy the runtime directory alongside Windows games.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use godot::classes::editor_export_platform::ExportMessageType;
use godot::classes::{
    EditorExportPlugin, EditorPlugin, IEditorExportPlugin, IEditorPlugin, ProjectSettings,
};
use godot::prelude::*;
use godot::register::info::PropertyHint;

use crate::project::{DEFAULT_DIRECTORY, DIRECTORY_SETTING, EXPORTED_DIRECTORY, source_directory};

#[derive(GodotClass)]
#[class(tool, base = EditorPlugin, init)]
struct MoyuEditorPlugin {
    base: Base<EditorPlugin>,
    exporter: Option<Gd<MoyuExportPlugin>>,
}

#[godot_api]
impl IEditorPlugin for MoyuEditorPlugin {
    fn enter_tree(&mut self) {
        let mut settings = ProjectSettings::singleton();
        let default = DEFAULT_DIRECTORY.to_variant();
        if !settings.has_setting(DIRECTORY_SETTING) {
            settings.set_setting(DIRECTORY_SETTING, &default);
        }
        settings.set_initial_value(DIRECTORY_SETTING, &default);
        settings.set_as_basic(DIRECTORY_SETTING, true);
        let mut info = VarDictionary::new();
        info.set("name", DIRECTORY_SETTING);
        info.set("type", VariantType::STRING.ord());
        info.set("hint", PropertyHint::DIR.ord());
        settings.add_property_info(&info);

        let exporter = MoyuExportPlugin::new_gd();
        self.base_mut().add_export_plugin(&exporter);
        self.exporter = Some(exporter);
    }

    fn exit_tree(&mut self) {
        if let Some(exporter) = self.exporter.take() {
            self.base_mut().remove_export_plugin(&exporter);
        }
    }
}

#[derive(GodotClass)]
#[class(tool, base = EditorExportPlugin, init)]
struct MoyuExportPlugin {
    base: Base<EditorExportPlugin>,
}

#[godot_api]
impl IEditorExportPlugin for MoyuExportPlugin {
    fn get_name(&self) -> GString {
        "Moyu".into()
    }

    fn export_begin(
        &mut self,
        features: PackedStringArray,
        _debug: bool,
        path: GString,
        _flags: u32,
    ) {
        // Pack-only exports have no executable to deploy the project next to.
        let path = path.to_string();
        if !features.contains("windows") || !path.to_ascii_lowercase().ends_with(".exe") {
            return;
        }
        if let Err(error) = deploy_project(Path::new(&path)) {
            let message = GString::from(&format!("{error:#}"));
            if let Some(mut platform) = self.base().get_export_platform() {
                platform.add_message(ExportMessageType::ERROR, "Moyu", &message);
            } else {
                godot_error!("Moyu export failed: {message}");
            }
        }
    }

    // Required by Godot's export API even though this plugin does not customize PCK contents.
    fn customize_resource(&mut self, _: Gd<Resource>, _: GString) -> Option<Gd<Resource>> {
        None
    }

    fn customize_scene(&mut self, _: Gd<Node>, _: GString) -> Option<Gd<Node>> {
        None
    }

    fn get_customization_configuration_hash(&self) -> u64 {
        0
    }
}

fn deploy_project(executable: &Path) -> Result<()> {
    let source = source_directory().map_err(anyhow::Error::msg)?;
    ensure!(
        source.join("index.json").is_file(),
        "Missing index.json in {} ({DIRECTORY_SETTING})",
        source.display()
    );
    let source = source.canonicalize()?;
    let output = executable
        .parent()
        .context("Missing export directory")?
        .join(".")
        .canonicalize()?;
    ensure!(
        !output.starts_with(&source),
        "Export outside the Moyu project directory"
    );
    let target = output.join(EXPORTED_DIRECTORY);
    if target.exists() {
        let existing = target.canonicalize()?;
        ensure!(
            !source.starts_with(&existing) && !existing.starts_with(&source),
            "The exported Moyu directory overlaps the source project"
        );
    }
    copy_directory(&source, &target)
        .with_context(|| format!("Cannot copy {} to {}", source.display(), target.display()))
}

fn copy_directory(source: &Path, target: &Path) -> Result<()> {
    // Never follow a destination link back into the source on a repeated export.
    ensure!(
        !target.is_symlink(),
        "Refusing to write through {}",
        target.display()
    );
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_name() == ".gdignore" {
            continue;
        }
        let path = entry.path();
        let dest = target.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_directory(&path, &dest)?;
        } else if kind.is_file() {
            ensure!(
                !dest.is_symlink(),
                "Refusing to write through {}",
                dest.display()
            );
            fs::copy(&path, &dest).with_context(|| format!("Cannot copy {}", path.display()))?;
        } else {
            anyhow::bail!("Expected a regular file or directory: {}", path.display());
        }
    }
    Ok(())
}
