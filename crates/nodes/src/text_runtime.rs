use std::sync::OnceLock;

use huozi::{FontSource, Huozi};
use log::{error, info};
use moyu_pal::config::{FontFile, FontSourceConfig, FontSourceKind, get_engine_config};
use moyu_pal::dir::assets_dir;
use moyu_pal::sync::{Mutex, MutexGuard};

/// Process-wide Huozi instance shared by text rendering and editing nodes.
pub struct TextRuntime {
    huozi: Mutex<Option<Huozi>>,
}

static RUNTIME: OnceLock<TextRuntime> = OnceLock::new();

pub fn text_runtime() -> &'static TextRuntime {
    RUNTIME.get_or_init(|| TextRuntime {
        huozi: Mutex::new(None),
    })
}

impl TextRuntime {
    pub fn lock(&self) -> MutexGuard<'_, Option<Huozi>> {
        self.huozi.lock()
    }

    pub fn with_huozi<R>(&self, f: impl FnOnce(&mut Huozi) -> R) -> Option<R> {
        let mut guard = self.huozi.lock();
        guard.as_mut().map(f)
    }

    pub fn init_huozi_from_data(&self, font_data: Vec<u8>) {
        match Huozi::new(vec![FontSource::new(font_data)]) {
            Ok(huozi) => {
                self.huozi.lock().replace(huozi);
            }
            Err(err) => error!("Failed to initialize text runtime: {err}"),
        }
    }

    pub fn init_huozi_from_env(&self) {
        if self.huozi.lock().is_some() {
            return;
        }
        moyu_pal::task::spawn(async {
            let font_files = match &get_engine_config().font_file {
                FontFile::Path(path) => vec![FontSourceConfig::Path(path.clone())],
                FontFile::Sources(sources) => sources.clone(),
            };
            let mut font_sources = Vec::with_capacity(font_files.len());

            for font_file in font_files {
                let (path, alias, kind) = match font_file {
                    FontSourceConfig::Path(path) => (path, None, None),
                    FontSourceConfig::Source { path, alias, kind } => (path, alias, kind),
                };
                let asset_full_path = assets_dir().join(&path).unwrap();
                info!("Loading font file: {}", asset_full_path);

                match moyu_pal::fs::read(&asset_full_path).await {
                    Ok(data) => {
                        let source = match alias {
                            Some(alias) => FontSource::with_alias(data, alias),
                            None => FontSource::new(data),
                        };
                        let source = match kind {
                            Some(FontSourceKind::Cjk) => {
                                source.with_kind(huozi::FontSourceKind::Cjk)
                            }
                            Some(FontSourceKind::Western) => {
                                source.with_kind(huozi::FontSourceKind::Western)
                            }
                            None => source,
                        };
                        font_sources.push(source);
                    }
                    Err(err) => error!("Failed to read font file {}: {err}", asset_full_path),
                }
            }

            match Huozi::new(font_sources) {
                Ok(huozi_instance) => {
                    text_runtime().huozi.lock().replace(huozi_instance);
                }
                Err(err) => error!("Failed to initialize text runtime: {err}"),
            }
        });
    }
}
