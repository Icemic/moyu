//! Godot owns the image and both sampling views. Only the wgpu view crosses into Core.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ash::vk::{self, Handle as _};
use godot::classes::rendering_device::{
    DataFormat, DriverResource, ShaderStage, TextureUsageBits as Usage, UniformType,
};
use godot::classes::{
    RdShaderSource, RdTextureFormat, RdTextureView, RdUniform, RenderingDevice, RenderingServer,
    Texture2D, Texture2Drd,
};
use godot::prelude::*;
use moyu_core::base::SurfaceSize;
use moyu_core::core::{FrameOutput, RenderTarget};
use moyu_pal::sync::Mutex;
use wgpu::{Device, TextureFormat, TextureUses, TextureView};
use wgpu_hal as hal;

// Stop allocating during a resize if the GPU falls behind. The node supplies the
// latest requested size on every frame, so intermediate requests need no queue.
const MAX_RETIRED: usize = 5;

struct Slot {
    size: (u32, u32),
    view: Option<TextureView>,
}

struct Target(Arc<Mutex<Slot>>);

impl FrameOutput for Target {
    fn size(&self) -> (u32, u32) {
        self.0.lock().size
    }

    fn format(&self) -> TextureFormat {
        TextureFormat::Rgba8Unorm
    }

    fn supports_copy_src(&self) -> bool {
        true
    }

    fn final_texture_usage(&self) -> Option<TextureUses> {
        Some(TextureUses::RESOURCE)
    }

    fn wait_before_refresh(&self) -> bool {
        false
    }

    fn set_size(&self, width: u32, height: u32) {
        self.0.lock().size = (width, height);
    }

    fn acquire(&self, _device: &Device) -> Option<RenderTarget> {
        self.0.lock().view.clone().map(RenderTarget::borrowed)
    }

    // Godot installs the new target before notifying Core of a resize.
    fn refresh(&self, _device: &Device) {}
    fn release(&self) {}
    fn recreate(&self, _device: &Device) {}
}

struct Prepared {
    rid: Rid,
    image: vk::Image,
    surface: SurfaceSize,
    uniform_set: Rid,
    submitted: Arc<AtomicBool>,
}

struct Borrowed {
    rid: Rid,
    returned: Arc<AtomicBool>,
}

pub struct Output {
    rd: Gd<RenderingDevice>,
    device: Device,
    shader: Rid,
    pipeline: Rid,
    slot: Arc<Mutex<Slot>>,
    binding: Option<Gd<Texture2Drd>>,
    next: Option<Prepared>,
    current: Option<Borrowed>,
    unpublished: bool,
    retired: Vec<Borrowed>,
}

impl Output {
    pub fn create(mut rd: Gd<RenderingDevice>, device: &Device, surface: SurfaceSize) -> Result<Self, String> {
        let mut source = RdShaderSource::new_gd();
        source.set_stage_source(ShaderStage::COMPUTE, include_str!("prepare_output.comp"));
        let code = rd.shader_compile_spirv_from_source(&source)
            .ok_or("could not compile the output initialization shader")?;
        let error = code.get_stage_compile_error(ShaderStage::COMPUTE);
        if !error.is_empty() {
            return Err(format!("compiling the output initialization shader: {error}"));
        }
        let shader = rd.shader_create_from_spirv(&code);
        if !shader.is_valid() {
            return Err("could not create the output initialization shader".into());
        }
        let pipeline = rd.compute_pipeline_create(shader);
        if !pipeline.is_valid() {
            rd.free_rid(shader);
            return Err("could not create the output initialization pipeline".into());
        }
        let mut output = Self {
            rd,
            device: device.clone(),
            shader,
            pipeline,
            slot: Arc::new(Mutex::new(Slot { size: surface.physical_size(), view: None })),
            binding: Some(Texture2Drd::new_gd()),
            next: None,
            current: None,
            unpublished: false,
            retired: Vec::new(),
        };
        output.prepare(surface)?;
        Ok(output)
    }

    pub fn target(&self) -> Box<dyn FrameOutput> {
        Box::new(Target(self.slot.clone()))
    }

    pub fn texture(&self) -> Gd<Texture2D> {
        self.binding.as_ref().unwrap().clone().upcast()
    }

    pub fn has_target(&self) -> bool {
        self.current.is_some()
    }

    pub fn bound(&self) -> bool {
        !self.unpublished && self.current.as_ref().is_some_and(|current| {
            self.binding.as_ref().unwrap().get_texture_rd_rid() == current.rid
        })
    }

    /// Initialize once per image. Otherwise Godot's first use can transition from
    /// UNDEFINED and discard the frame wgpu just rendered.
    pub fn prepare(&mut self, surface: SurfaceSize) -> Result<(), String> {
        if self.next.is_some() || self.retired.len() >= MAX_RETIRED {
            return Ok(());
        }
        let (width, height) = surface.physical_size();
        let limit = self.device.limits().max_texture_dimension_2d;
        if width.max(height) > limit {
            return Err(format!("output {width}x{height} exceeds the wgpu dimension limit {limit}"));
        }
        let mut format = RdTextureFormat::new_gd();
        format.set_width(width);
        format.set_height(height);
        format.set_format(DataFormat::R8G8B8A8_UNORM);
        format.set_usage_bits(Usage::SAMPLING_BIT | Usage::COLOR_ATTACHMENT_BIT
            | Usage::CAN_COPY_FROM_BIT | Usage::CAN_COPY_TO_BIT);
        format.add_shareable_format(DataFormat::R8G8B8A8_UNORM);
        format.add_shareable_format(DataFormat::R8G8B8A8_SRGB);
        let rid = self.rd.texture_create(&format, &RdTextureView::new_gd());
        if !rid.is_valid() {
            return Err(format!("could not allocate the {width}x{height} Godot output"));
        }
        let image = self.rd.get_driver_resource(DriverResource::TEXTURE, rid, 0);
        if image == 0 {
            self.rd.free_rid(rid);
            return Err("Godot returned no Vulkan image for the output".into());
        }
        let mut uniform = RdUniform::new_gd();
        uniform.set_uniform_type(UniformType::TEXTURE);
        uniform.set_binding(0);
        uniform.add_id(rid);
        let uniform_set = self.rd.uniform_set_create(&array![&uniform], self.shader, 0);
        if !uniform_set.is_valid() {
            self.rd.free_rid(rid);
            return Err("could not bind the output for initialization".into());
        }
        if self.rd.texture_clear(rid, Color::BLACK, 0, 1, 0, 1) != godot::global::Error::OK {
            self.rd.free_rid(uniform_set);
            self.rd.free_rid(rid);
            return Err("could not clear the Godot output".into());
        }
        let list = self.rd.compute_list_begin();
        self.rd.compute_list_bind_compute_pipeline(list, self.pipeline);
        self.rd.compute_list_bind_uniform_set(list, uniform_set, 0);
        self.rd.compute_list_dispatch(list, 1, 1, 1);
        self.rd.compute_list_end();

        // This marks submission order on the shared queue, not GPU completion.
        let submitted = Arc::new(AtomicBool::new(false));
        let flag = submitted.clone();
        RenderingServer::singleton().request_frame_drawn_callback(&Callable::from_fn(
            "moyu_output_initialized", move |_| flag.store(true, Ordering::Release),
        ));
        log::debug!("prepared output {rid:?}, image {image:016X}, {width}x{height}");
        self.next = Some(Prepared {
            rid,
            image: vk::Image::from_raw(image),
            surface,
            uniform_set,
            submitted,
        });
        Ok(())
    }

    /// Switch the render target, but leave the scene sampling its old image until publish.
    pub fn activate(&mut self) -> Option<SurfaceSize> {
        let next = self.next.as_ref()?;
        if !next.submitted.load(Ordering::Acquire) || (self.current.is_some() && !self.bound()) {
            return None;
        }
        let Prepared { rid, image, surface, uniform_set, .. } = self.next.take().unwrap();
        self.rd.free_rid(uniform_set);
        let (width, height) = surface.physical_size();
        let desc = wgpu::TextureDescriptor {
            label: Some("Godot frame output"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[TextureFormat::Rgba8UnormSrgb],
        };
        let raw_desc = hal::TextureDescriptor {
            label: None,
            size: desc.size,
            mip_level_count: desc.mip_level_count,
            sample_count: desc.sample_count,
            dimension: desc.dimension,
            format: desc.format,
            usage: TextureUses::COLOR_TARGET | TextureUses::RESOURCE | TextureUses::COPY_SRC,
            memory_flags: hal::MemoryFlags::empty(),
            view_formats: desc.view_formats.to_vec(),
        };
        let returned = Arc::new(AtomicBool::new(false));
        let flag = returned.clone();
        // SAFETY: Bridge wraps this RD's Vulkan device. prepare created this mutable
        // image with both view formats, and RD has submitted the clear and sampling
        // transition. Keep the RID (including its memory) until HAL gives it back.
        let raw = unsafe {
            let device = self.device.as_hal::<hal::api::Vulkan>().unwrap();
            device.texture_from_raw(
                image, &raw_desc, Some(Box::new(move || flag.store(true, Ordering::Release))),
                hal::vulkan::TextureMemory::External,
            )
        };
        let texture = unsafe {
            self.device.create_texture_from_hal::<hal::api::Vulkan>(raw, &desc, TextureUses::RESOURCE)
        };
        let view = texture.create_view(&Default::default());
        if let Some(old) = self.current.replace(Borrowed { rid, returned }) {
            self.retired.push(old);
        }
        log::debug!("activated output {rid:?}, {} retired", self.retired.len());
        self.slot.lock().view = Some(view);
        self.unpublished = true;
        Some(surface)
    }

    pub fn publish(&mut self) {
        if self.unpublished {
            self.binding.as_mut().unwrap().set_texture_rd_rid(self.current.as_ref().unwrap().rid);
            self.unpublished = false;
        }
    }

    /// Detach the scene before stopping the runtime, keeping the image owners alive.
    pub fn unbind(&mut self) {
        self.binding.take();
    }

    /// Rebinding ends scene use. HAL's callback ends wgpu use. RD defers the
    /// underlying image destruction until its own frames have finished.
    pub fn poll(&mut self) {
        if !self.retired.is_empty() && self.bound() {
            let _ = self.device.poll(wgpu::PollType::Poll);
            self.release_returned();
        }
    }

    fn release_returned(&mut self) {
        self.retired.retain(|image| {
            if !image.returned.load(Ordering::Acquire) {
                return true;
            }
            self.rd.free_rid(image.rid);
            log::debug!("released output {:?}", image.rid);
            false
        });
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.unbind();
        if let Some(next) = self.next.take() {
            self.rd.free_rid(next.uniform_set);
            self.rd.free_rid(next.rid);
        }
        self.rd.free_rid(self.pipeline);
        self.rd.free_rid(self.shader);
        if let Some(current) = self.current.take() {
            self.retired.push(current);
            self.slot.lock().view.take();
            // Only shutdown waits. No frame or resize blocks on GPU completion.
            if let Err(error) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
                log::error!("waiting for the last output frame: {error}");
            }
            self.release_returned();
            if !self.retired.is_empty() {
                log::error!("wgpu still holds {} Godot output images", self.retired.len());
            }
        }
    }
}
