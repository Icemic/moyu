//! Handing the engine's frames to Godot.
//!
//! The engine renders into a texture of its own on Godot's device. Registering that
//! image as a Godot texture is all it takes for Godot to sample it, but three details
//! decide whether the picture is right:
//!
//! - **Two registrations per image.** The 2D canvas samples the image as UNORM, while a
//!   3D material albedo wants an sRGB view; registering only one of them leaves either
//!   the 2D or the 3D consumer black. The engine's output texture declares
//!   `Rgba8UnormSrgb` as a view format, which is what makes both views legal.
//! - **The binding is asynchronous.** `Texture2DRD` resolves its RID through the render
//!   thread, so consumers must wait for the binding to land, or they show Godot's
//!   placeholder instead. [`Output::bound`] answers whether it landed.
//! - **The previous image stays alive through a rebind.** After a resize the engine
//!   replaces its texture; freeing the old registration before the rebind is confirmed
//!   would leave Godot sampling a destroyed image.

use ash::vk::Handle as _;
use godot::classes::rendering_device::{DataFormat, TextureSamples, TextureType, TextureUsageBits};
use godot::classes::{RenderingDevice, Texture2D, Texture2Drd};
use godot::prelude::*;
use wgpu_hal as hal;

/// The Vulkan image behind a wgpu texture, as a raw handle.
fn image_of(texture: &wgpu::Texture) -> Result<u64, String> {
    let guard = unsafe { texture.as_hal::<hal::api::Vulkan>() };
    let Some(guard) = guard else {
        return Err("the frame texture has no Vulkan handle (not a Vulkan device?)".into());
    };
    Ok(unsafe { guard.raw_handle() }.as_raw())
}

/// Registers one view of an image as a Godot rendering-device texture.
fn register_view(
    rd: &mut Gd<RenderingDevice>,
    format: DataFormat,
    image: u64,
    size: (u32, u32),
) -> Result<Rid, String> {
    let rid = rd.texture_create_from_extension(
        TextureType::TYPE_2D,
        format,
        TextureSamples::SAMPLES_1,
        TextureUsageBits::SAMPLING_BIT,
        image,
        size.0 as u64,
        size.1 as u64,
        1,
        1,
    );

    if rid.is_valid() && rd.texture_is_valid(rid) {
        Ok(rid)
    } else {
        Err(format!(
            "registering a {format:?} view of image 0x{image:X} failed"
        ))
    }
}

/// A target that was replaced and whose registrations are still in use by Godot.
struct Retired {
    /// Keeps the image alive until Godot stops sampling it; never read on purpose.
    _frame_texture: wgpu::Texture,
    rid: Rid,
    rid_srgb: Rid,
}

/// The engine's frame texture, registered with Godot.
pub struct Output {
    rd: Gd<RenderingDevice>,
    /// Linear (UNORM) view: what 2D consumers sample.
    texture: Gd<Texture2Drd>,
    /// sRGB view: what a 3D material albedo samples.
    texture_srgb: Gd<Texture2Drd>,
    rid: Rid,
    rid_srgb: Rid,
    image: u64,
    size: (u32, u32),
    /// Keeps the frame texture alive while Godot samples it.
    frame_texture: wgpu::Texture,
    retired: Option<Retired>,
}

impl Output {
    /// Register the engine's current frame texture with Godot.
    pub fn create(
        mut rd: Gd<RenderingDevice>,
        frame_texture: wgpu::Texture,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let image = image_of(&frame_texture)?;

        let rid = register_view(&mut rd, DataFormat::R8G8B8A8_UNORM, image, size)?;
        let rid_srgb = register_view(&mut rd, DataFormat::R8G8B8A8_SRGB, image, size)?;

        let mut texture = Texture2Drd::new_gd();
        texture.set_texture_rd_rid(rid);
        let mut texture_srgb = Texture2Drd::new_gd();
        texture_srgb.set_texture_rd_rid(rid_srgb);

        Ok(Self {
            rd,
            texture,
            texture_srgb,
            rid,
            rid_srgb,
            image,
            size,
            frame_texture,
            retired: None,
        })
    }

    /// The texture 2D consumers display.
    pub fn texture(&self) -> Gd<Texture2D> {
        self.texture.clone().upcast()
    }

    /// The texture 3D material albedo samples, as sRGB.
    pub fn texture_srgb(&self) -> Gd<Texture2D> {
        self.texture_srgb.clone().upcast()
    }

    /// Whether Godot's own bindings reference these registrations. Consumers should wait
    /// for this before showing the texture.
    pub fn bound(&self) -> bool {
        let linear = self.texture.get_texture_rd_rid();
        let srgb = self.texture_srgb.get_texture_rd_rid();

        linear.is_valid()
            && linear.to_u64() == self.rid.to_u64()
            && srgb.is_valid()
            && srgb.to_u64() == self.rid_srgb.to_u64()
    }

    /// Follow the engine's frame texture, re-registering it when the engine replaced it.
    ///
    /// The engine swaps its texture on a resize; the old image stays alive here until the
    /// rebind lands, so Godot never samples a freed image.
    pub fn sync(&mut self, frame_texture: wgpu::Texture) -> Result<(), String> {
        let image = image_of(&frame_texture)?;
        if image == self.image {
            self.frame_texture = frame_texture;
            return Ok(());
        }

        let size = (frame_texture.width(), frame_texture.height());
        let rid = register_view(&mut self.rd, DataFormat::R8G8B8A8_UNORM, image, size)?;
        let rid_srgb = register_view(&mut self.rd, DataFormat::R8G8B8A8_SRGB, image, size)?;

        self.texture.set_texture_rd_rid(rid);
        self.texture_srgb.set_texture_rd_rid(rid_srgb);

        let previous = std::mem::replace(&mut self.frame_texture, frame_texture);
        self.retired = Some(Retired {
            _frame_texture: previous,
            rid: self.rid,
            rid_srgb: self.rid_srgb,
        });
        self.rid = rid;
        self.rid_srgb = rid_srgb;
        self.image = image;
        self.size = size;

        Ok(())
    }

    /// Release a retired target once Godot confirmed the rebind.
    pub fn poll(&mut self) {
        let Some(retired) = self.retired.take() else {
            return;
        };

        if !self.bound() {
            self.retired = Some(retired);
            return;
        }

        self.rd.free_rid(retired.rid);
        self.rd.free_rid(retired.rid_srgb);
        drop(retired);
    }

    /// Drop the registered textures. Every consumer must have let go of them first, or
    /// Godot's invalidation callback will look for a texture that is already gone.
    pub fn teardown(self) {
        let Self {
            mut rd,
            texture,
            texture_srgb,
            rid,
            rid_srgb,
            retired,
            ..
        } = self;

        drop(texture);
        drop(texture_srgb);
        rd.free_rid(rid);
        rd.free_rid(rid_srgb);

        if let Some(retired) = retired {
            rd.free_rid(retired.rid);
            rd.free_rid(retired.rid_srgb);
        }
    }
}
