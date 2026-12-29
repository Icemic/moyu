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

mod profile;

use ash::vk;
use ash::vk::Handle as _;
use wgpu_hal as hal;

use crate::handles::RawHandles;

/// Godot 4.7.2 uses volk on Windows. Reuse the loaded module and verify that
/// ash resolves the same global dispatcher before using any host handles.
#[cfg(windows)]
fn loader() -> Result<ash::Entry, String> {
    let module = libloading::os::windows::Library::open_already_loaded("vulkan-1.dll")
        .map_err(|e| format!("locating Godot's Vulkan loader: {e}"))?;
    let get_proc = unsafe { module.get::<vk::PFN_vkGetInstanceProcAddr>(c"vkGetInstanceProcAddr") }
        .map_err(|e| format!("locating vkGetInstanceProcAddr: {e}"))?;
    let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("loading Vulkan: {e}"))?;
    if !std::ptr::fn_addr_eq(*get_proc, entry.static_fn().get_instance_proc_addr) {
        return Err("Godot and ash resolved different Vulkan loaders".into());
    }
    Ok(entry)
}

#[cfg(not(windows))]
fn loader() -> Result<ash::Entry, String> {
    Err("Vulkan device sharing is only supported on Windows".into())
}

/// The engine's graphics objects, built on Godot's device.
///
/// The HAL device and adapter retain the shared instance until their last use.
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
        let entry = loader()?;
        let version = unsafe { entry.try_enumerate_instance_version() }
            .map_err(|e| format!("querying Vulkan loader version: {e}"))?
            .unwrap_or(vk::API_VERSION_1_0);
        if version < profile::API {
            return Err("the Vulkan loader must support Vulkan 1.2".into());
        }

        let raw_instance = vk::Instance::from_raw(handles.instance);
        let physical_device = vk::PhysicalDevice::from_raw(handles.physical_device);
        let raw_device_handle = vk::Device::from_raw(handles.device);
        let queue_handle = vk::Queue::from_raw(handles.queue);

        // Function tables. ash never destroys handles it loaded; destruction stays with Godot.
        let ash_instance = unsafe { ash::Instance::load(entry.static_fn(), raw_instance) };
        let ash_device = unsafe { ash::Device::load(ash_instance.fp_v1_0(), raw_device_handle) };

        // All four handles come from one RenderingDeviceDriverVulkan. Check
        // membership at the application dispatch level, not across Vulkan layers.
        let devices = unsafe { ash_instance.enumerate_physical_devices() }
            .map_err(|e| format!("enumerating Vulkan devices: {e}"))?;
        if !devices.contains(&physical_device) {
            return Err("Godot's physical device does not belong to its Vulkan instance".into());
        }
        let queue_family = handles.queue_family;
        let families = unsafe { ash_instance.get_physical_device_queue_family_properties(physical_device) };
        let family = families.get(queue_family as usize).ok_or("invalid Vulkan queue family")?;
        if family.queue_count == 0
            || !family.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
        {
            return Err(format!("queue family {queue_family} must support graphics and compute"));
        }
        // _add_queue_create_info creates one queue per eligible family, without
        // special flags. Only query the family the host actually selected.
        let queue_index = 0;
        if unsafe { ash_device.get_device_queue(queue_family, queue_index) } != queue_handle {
            return Err(format!("Godot's main queue does not match family {queue_family}, index 0"));
        }

        let (entry, ash_instance, drop_instance) = profile::install(entry, ash_instance, physical_device)?;
        let flags = wgpu::InstanceFlags::empty();
        // On Windows, _initialize_instance_extensions requests these four
        // extensions whenever available. HAL needs no host debug extensions.
        let extensions = hal::vulkan::Instance::desired_extensions(&entry, profile::API, flags)
            .map_err(|e| format!("querying Vulkan instance extensions: {e}"))?;
        let required = [
            ash::khr::surface::NAME,
            ash::khr::win32_surface::NAME,
            ash::khr::get_physical_device_properties2::NAME,
        ];
        if !required.iter().all(|ext| extensions.contains(ext))
            || extensions.iter().any(|ext| {
                !required.contains(ext) && *ext != ash::ext::swapchain_colorspace::NAME
            })
        {
            return Err(format!("unsupported Vulkan instance extensions: {extensions:?}"));
        }

        // Godot requests 1.2 even when the loader supports a higher version.
        // The global entry points are unchanged. Godot retains ownership.
        let hal_instance = unsafe {
            hal::vulkan::Instance::from_raw(
                entry,
                // wgpu-hal takes the ash function table; the VkInstance handle lives inside it.
                ash_instance,
                profile::API,
                0, // android_sdk_version
                None,
                extensions,
                flags,
                wgpu::MemoryBudgetThresholds::default(),
                false, // has_nv_optimus
                Some(drop_instance),
            )
            .map_err(|e| format!("vulkan::Instance::from_raw failed: {e}"))?
        };

        let exposed = hal_instance
            .expose_adapter(physical_device)
            .ok_or("expose_adapter returned None for Godot's physical device")?;
        let enabled = profile::check_device(&exposed.adapter)?;
        log::info!("bridged device: {} (Vulkan 1.2, queue {queue_family}:{queue_index})", exposed.info.name);

        let limits = exposed.capabilities.limits.clone();
        let memory_hints = wgpu::MemoryHints::default();

        let drop_device: hal::DropCallback = Box::new(|| {
            log::debug!("[bridge] hal device released; Godot keeps VkDevice ownership");
        });
        // Godot created this device from the same physical device and queue
        // family. Only the verified subset of enabled features is visible to HAL.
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
