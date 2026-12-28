//! Wrapping Godot's Vulkan device in wgpu-hal and wgpu-core.
//!
//! Device initialization:
//!
//! ```text
//! raw handles (Godot)
//!   -> ash (instance / device function tables)
//!   -> wgpu_hal::vulkan::Instance::from_raw      (drop callback: Godot keeps ownership)
//!   -> Instance::expose_adapter                  (Godot's physical device)
//!   -> Adapter::device_from_raw                  (drop callback: Godot keeps ownership)
//!   -> wgpu::Instance::from_hal / create_adapter_from_hal / create_device_from_hal
//! ```
//!
//! Passing the drop callbacks is what keeps the engine from destroying Godot's device and
//! instance when the engine shuts down.

use std::ffi::CStr;

use ash::vk;
use ash::vk::Handle as _;
use wgpu_hal as hal;

use crate::handles::RawHandles;

/// Device extensions Godot enables unconditionally.
const GODOT_REQUIRED_EXTENSIONS: &[&CStr] = &[ash::khr::swapchain::NAME];

/// Device extensions Godot enables when the driver supports them. The bridge mirrors
/// that policy, which is what the wgpu-hal contract expects of the list it is given.
const GODOT_OPTIONAL_EXTENSIONS: &[&CStr] = &[
    ash::khr::multiview::NAME,
    ash::khr::fragment_shading_rate::NAME,
    ash::khr::create_renderpass2::NAME,
    ash::khr::shader_float16_int8::NAME,
    ash::khr::storage_buffer_storage_class::NAME,
    ash::khr::_16bit_storage::NAME,
    ash::khr::image_format_list::NAME,
    ash::khr::maintenance2::NAME,
    ash::ext::pipeline_creation_cache_control::NAME,
    ash::ext::subgroup_size_control::NAME,
    ash::ext::astc_decode_mode::NAME,
    ash::khr::buffer_device_address::NAME,
    ash::ext::device_fault::NAME,
];

/// Instance extensions the engine declares as enabled on Godot's instance.
const ENABLED_INSTANCE_EXTENSIONS: &[&CStr] = &[
    ash::khr::surface::NAME,
    ash::khr::win32_surface::NAME,
    ash::khr::get_physical_device_properties2::NAME,
];

/// The engine's graphics objects, built on Godot's device.
///
/// Field order doubles as drop order: the device is released before the adapter and the
/// instance wrapper that created it. Both hal wrappers carry a drop callback, so nothing
/// here destroys a handle Godot owns.
pub struct Bridge {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    #[allow(dead_code)]
    wgpu_instance: wgpu::Instance,
    #[allow(dead_code)]
    wgpu_adapter: wgpu::Adapter,
}

impl Bridge {
    /// The wgpu instance the engine renders through, for callers that need to pass it on.
    pub fn instance(&self) -> wgpu::Instance {
        self.wgpu_instance.clone()
    }

    /// Build the full Godot-to-wgpu bridge. Every failure message names the step, because
    /// this is the one place where a Godot/engine mismatch shows up.
    pub fn open(handles: &RawHandles) -> Result<Self, String> {
        let entry =
            unsafe { ash::Entry::load() }.map_err(|e| format!("ash::Entry::load failed: {e}"))?;

        let raw_instance = vk::Instance::from_raw(handles.instance);
        let physical_device = vk::PhysicalDevice::from_raw(handles.physical_device);
        let raw_device_handle = vk::Device::from_raw(handles.device);
        let queue_handle = vk::Queue::from_raw(handles.queue);

        // Function tables. ash never destroys handles it loaded; destruction stays with Godot.
        let ash_instance = unsafe { ash::Instance::load(entry.static_fn(), raw_instance) };
        let ash_device = unsafe { ash::Device::load(ash_instance.fp_v1_0(), raw_device_handle) };

        let (queue_family, queue_index) =
            resolve_queue(&ash_instance, &ash_device, physical_device, queue_handle).ok_or_else(
                || {
                    format!(
                        "could not locate VkQueue 0x{:X} among the device's queue families",
                        handles.queue
                    )
                },
            )?;

        let available_extensions =
            unsafe { ash_instance.enumerate_device_extension_properties(physical_device) }
                .map_err(|e| format!("enumerate_device_extension_properties failed: {e}"))?;
        let has_available = |name: &CStr| {
            available_extensions
                .iter()
                .any(|p| p.extension_name_as_c_str() == Ok(name))
        };

        let mut enabled: Vec<&'static CStr> = GODOT_REQUIRED_EXTENSIONS.to_vec();
        for extension in GODOT_OPTIONAL_EXTENSIONS {
            if has_available(extension) {
                enabled.push(extension);
            }
        }

        let instance_api_version = unsafe { entry.try_enumerate_instance_version() }
            .ok()
            .flatten()
            .unwrap_or(vk::API_VERSION_1_0);

        let drop_instance: hal::DropCallback = Box::new(|| {
            log::debug!("[bridge] hal instance released; Godot keeps VkInstance ownership");
        });
        let hal_instance = unsafe {
            hal::vulkan::Instance::from_raw(
                entry,
                // wgpu-hal takes the ash function table; the VkInstance handle lives inside it.
                ash_instance,
                instance_api_version,
                0, // android_sdk_version
                None,
                ENABLED_INSTANCE_EXTENSIONS.to_vec(),
                wgpu::InstanceFlags::empty(),
                wgpu::MemoryBudgetThresholds::default(),
                false, // has_nv_optimus
                Some(drop_instance),
            )
            .map_err(|e| format!("vulkan::Instance::from_raw failed: {e}"))?
        };

        let exposed = hal_instance
            .expose_adapter(physical_device)
            .ok_or("expose_adapter returned None for Godot's physical device")?;
        log::info!("bridged device: {}", exposed.info.name);

        let limits = exposed.capabilities.limits.clone();
        let memory_hints = wgpu::MemoryHints::default();

        let drop_device: hal::DropCallback = Box::new(|| {
            log::debug!("[bridge] hal device released; Godot keeps VkDevice ownership");
        });
        let open_device = unsafe {
            exposed.adapter.device_from_raw(
                ash_device,
                Some(drop_device),
                &enabled,
                wgpu::Features::empty(),
                &limits,
                &memory_hints,
                queue_family,
                queue_index,
            )
        }
        .map_err(|e| format!("device_from_raw failed: {e:?}"))?;

        let wgpu_instance = unsafe { wgpu::Instance::from_hal::<hal::api::Vulkan>(hal_instance) };
        let wgpu_adapter =
            unsafe { wgpu_instance.create_adapter_from_hal::<hal::api::Vulkan>(exposed) };

        let descriptor = wgpu::DeviceDescriptor {
            label: Some("moyu-godot"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        };
        let (device, queue) = unsafe {
            wgpu_adapter.create_device_from_hal::<hal::api::Vulkan>(open_device, &descriptor)
        }
        .map_err(|e| format!("create_device_from_hal failed: {e}"))?;

        Ok(Self {
            device,
            queue,
            wgpu_instance,
            wgpu_adapter,
        })
    }
}

/// Locates a `VkQueue` among the device's families by asking the driver for each
/// family's queue 0 and comparing handles.
fn resolve_queue(
    ash_instance: &ash::Instance,
    ash_device: &ash::Device,
    physical_device: vk::PhysicalDevice,
    queue_handle: vk::Queue,
) -> Option<(u32, u32)> {
    let families =
        unsafe { ash_instance.get_physical_device_queue_family_properties(physical_device) };
    let relevant = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER;

    for (family_index, family) in families.iter().enumerate() {
        // Godot only creates queues in families supporting at least one of these.
        if (family.queue_flags & relevant).is_empty() {
            continue;
        }
        // Godot creates at most one queue per relevant family, so only index 0 exists on
        // the device; probing further indices would be invalid usage.
        let candidate = unsafe { ash_device.get_device_queue(family_index as u32, 0) };
        if candidate == queue_handle {
            return Some((family_index as u32, 0));
        }
    }

    None
}
