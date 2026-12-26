mod opus_decoder;

use std::sync::LazyLock;

use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::formats::probe::Probe;
use symphonia::default::register_enabled_codecs;

use opus_decoder::OpusDecoder;

static CUSTOM_CODEC_REGISTRY: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut registry = CodecRegistry::new();
    register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<OpusDecoder>();

    registry
});

/// Returns the shared codec registry with Opus support.
pub fn get_codec() -> &'static CodecRegistry {
    &CUSTOM_CODEC_REGISTRY
}

/// Returns the default probe for container format detection.
pub fn get_probe() -> &'static Probe {
    symphonia::default::get_probe()
}
