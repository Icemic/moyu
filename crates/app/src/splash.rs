//! The splash screen shown while the project script is starting up.
//!
//! It draws the engine logo over a white background and fades both in, then fades the
//! logo out and removes both nodes. The caller decides whether it runs at all; a
//! project that skips the splash goes straight to the `ready` event.

use std::sync::Arc;

use moyu_core::traits::Node;
use moyu_resource::types::AssetKind;

pub async fn show_splash_screen(core: Arc<moyu_core::core::Core>) {
    use moyu_nodes::nodes::*;

    let Some(graphics) = core.graphics() else {
        return;
    };

    let (width, height) = core.stage_size().logical_size_f32();

    let node_bg = {
        let mut n = Sprite::new("splash-bg".to_string());
        let asset_id = graphics.resource_manager().insert_asset(
            AssetKind::Texture,
            "builtin:white",
            include_bytes!("../static/white.png").to_vec(),
        );

        n.area = [0.0, 0.0, width / 3840., height / 2400.];
        n.next_texture_id.store(Some(asset_id));
        n.into_node_lock()
    };

    let node = {
        let n = Sprite::new("splash".to_string());
        let asset_id = graphics.resource_manager().insert_asset(
            AssetKind::Texture,
            "builtin:logo",
            include_bytes!("../static/logo.png").to_vec(),
        );
        n.next_texture_id.store(Some(asset_id));
        n.into_node_lock()
    };

    // create sprite and load texture
    {
        let mut node = node.write();

        // logo size is 3840x2400 (16:10), scale as cover the whole screen
        let scale_x = width / 3840.0;
        let scale_y = height / 2400.0;
        let scale = scale_x.max(scale_y);
        node.base_mut().set_scale(scale, scale);
        node.base_mut().set_translate(
            (width / 2.0) - (3840.0 * scale / 2.0),
            (height / 2.0) - (2400.0 * scale / 2.0),
        );
        node.base_mut().set_opacity(0.0);
        node.base_mut().set_interactive(false);
    }

    // add to root node
    {
        let root = core.root_node();
        let mut root = root.write();
        root.base_mut().add_child(node_bg.clone());
        root.base_mut().add_child(node.clone());
    }
    core.mark_dirty();

    let instant = moyu_pal::time::Instant::now();

    // fade-in-out effect
    loop {
        let elapsed = instant.elapsed();
        if elapsed.as_millis() > 2000 {
            break;
        }

        let opacity = fade_in_out(elapsed.as_millis() as f32 / 2000.0);

        if let Some(mut node) = node.try_write() {
            node.base_mut().set_opacity(opacity);
        }

        moyu_pal::time::wait_animation_frame().await;
    }

    // remove splash screen
    {
        let root = core.root_node();
        let mut root = root.write();
        root.base_mut().remove_child(node);
        root.base_mut().remove_child(node_bg);
    }
    core.mark_dirty();
}

#[inline]
fn fade_in_out(progress: f32) -> f32 {
    // progress is in range [0.0, 1.0]
    // fade in for first half, fade out for second half
    if progress < 0.4 {
        ease_in_quart(progress * 2.5) // fade in
    } else if progress < 0.6 {
        1.0 // hold
    } else {
        1.0 - ease_out_cubic((progress - 0.6) * 2.5) // fade out
    }
}

#[inline]
fn ease_in_quart(x: f32) -> f32 {
    x * x * x * x
}

#[inline]
fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}
