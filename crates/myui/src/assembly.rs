//! UI-only engine assembly: built-in UI nodes, renderers, `SystemPlugin`, and custom cursors.

use std::sync::Arc;

use anyhow::Context;
use moyu_core::base::load_cursors;
use moyu_core::core::Core;
use moyu_core::plugins::SystemPlugin;
use moyu_nodes::nodes::{
    Animation, Backdrop, Clip, Editable, Filter, HBox, Input, Rect, Shader, ShaderSlot, Sprite,
    Text, VBox,
};
use moyu_nodes::renderer::{
    AnimationRenderer, BackdropRenderer, ClipRenderer, InputRenderer, OffscreenPassRenderer,
    RectRenderer, ShaderRenderer, ShaderSlotRenderer, SpriteRenderer, TextGpu, TextRenderer,
};
use moyu_pal::config::get_engine_config;
use moyu_pal::sync::Mutex;

/// Register the UI-only built-in node types and their renderers onto `core`.
///
/// Graphics must already be initialized so renderers match the frame output
/// texture format and sample count.
pub(crate) fn register_ui_builtins(core: &Arc<Core>) {
    core.register_node_type::<moyu_core::nodes::Container>("container");
    core.register_node_type::<VBox>("vbox");
    core.register_node_type::<HBox>("hbox");
    core.register_node_type::<Rect>("rect");
    core.register_node_type::<Sprite>("sprite");
    core.register_node_type::<Text>("text");
    core.register_node_type::<Input>("input");
    core.register_node_type::<Editable>("editable");
    core.register_node_type::<Clip>("clip");
    core.register_node_type::<Filter>("filter");
    core.register_node_type::<Backdrop>("backdrop");
    core.register_node_type::<Shader>("shader");
    core.register_node_type::<ShaderSlot>("shader-slot");
    core.register_node_type::<Animation>("animation");

    let Some(graphics) = core.graphics() else {
        log::warn!("graphics is not initialized, built-in UI nodes have no renderers");
        return;
    };

    let device = graphics.device();
    let format = graphics.output_format();
    let sample_count = graphics.sample_count();

    graphics.register_renderer(
        "rect",
        Box::new(RectRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer(
        "sprite",
        Box::new(SpriteRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer(
        "clip",
        Box::new(ClipRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer(
        "filter",
        Box::new(OffscreenPassRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer(
        "backdrop",
        Box::new(BackdropRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer(
        "shader",
        Box::new(ShaderRenderer::new(device, format, sample_count)),
    );
    graphics.register_renderer("shader-slot", Box::new(ShaderSlotRenderer::new()));
    graphics.register_renderer(
        "animation",
        Box::new(AnimationRenderer::new(device, format, sample_count)),
    );

    let text_gpu = Arc::new(TextGpu::new(device, format, sample_count));
    let text_renderer = TextRenderer::new(text_gpu.clone());
    text_renderer.init_huozi_from_env();
    graphics.register_renderer("text", Box::new(text_renderer));
    graphics.register_renderer(
        "input",
        Box::new(InputRenderer::new(device, format, sample_count, text_gpu)),
    );
}

/// Initialize graphics, UI-only built-in nodes, `SystemPlugin`, and custom cursors.
pub(crate) async fn prepare_ui(core: &Arc<Core>) -> anyhow::Result<()> {
    let backend = get_engine_config().backend;
    log::info!("Initializing myui graphics ({backend:?})");
    #[cfg(native)]
    let result = core.init_graphics();
    #[cfg(web)]
    let result = core.init_graphics().await;
    result.with_context(|| format!("Failed to initialize graphics ({backend:?})"))?;

    register_ui_builtins(core);

    let system = SystemPlugin::new(core.clone());
    core.register_plugin("system", Arc::new(Mutex::new(system)));

    if let Some(cursor_config) = &get_engine_config().cursor {
        core.set_custom_cursors(load_cursors(cursor_config).await);
    }

    Ok(())
}
