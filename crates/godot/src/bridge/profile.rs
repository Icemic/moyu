//! Vulkan capabilities shared by official Godot 4.7.2 and wgpu-hal 30.0.2.
//!
//! HAL inspects a physical device as if it were about to create its own logical
//! device. Limit only its private query table to the subset Godot actually enabled.
//! All object creation, dispatch and submission still go through the host loader.

use std::ffi::{CStr, c_char};

use ash::vk;
use moyu_pal::sync::RwLock;

pub(super) const API: u32 = vk::API_VERSION_1_2;

struct Profile {
    entry: ash::Entry,
    instance: ash::Instance,
    physical: vk::PhysicalDevice,
    swapchain: vk::ExtensionProperties,
    core: vk::PhysicalDeviceFeatures,
    unknown: Option<vk::StructureType>,
}

// Vulkan query callbacks have no user-data parameter. The engine admits one
// session per process. Its HAL instance drop callback also releases the loader.
static PROFILE: RwLock<Option<Profile>> = RwLock::new(None);

// Dropping an unconsumed callback must also release the profile on import failure.
struct ProfileGuard;

impl Drop for ProfileGuard {
    fn drop(&mut self) {
        PROFILE.write().take();
    }
}

pub(super) fn install(
    entry: ash::Entry,
    instance: ash::Instance,
    physical: vk::PhysicalDevice,
) -> Result<(ash::Entry, ash::Instance, wgpu_hal::DropCallback), String> {
    let properties = unsafe { instance.get_physical_device_properties(physical) };
    if properties.api_version < API {
        return Err("the Vulkan physical device must support Vulkan 1.2".into());
    }
    // _initialize_device_extensions requires swapchain. _check_device_features
    // requests each of the following core features whenever supported. No other
    // supported feature or extension is assumed to be enabled on the device.
    let swapchain = unsafe { instance.enumerate_device_extension_properties(physical) }
        .map_err(|e| format!("querying Vulkan device extensions: {e}"))?
        .into_iter()
        .find(|p| p.extension_name_as_c_str() == Ok(ash::khr::swapchain::NAME))
        .ok_or("missing VK_KHR_swapchain")?;
    let hardware = unsafe { instance.get_physical_device_features(physical) };
    let core = vk::PhysicalDeviceFeatures {
        image_cube_array: hardware.image_cube_array,
        independent_blend: hardware.independent_blend,
        sample_rate_shading: hardware.sample_rate_shading,
        multi_draw_indirect: hardware.multi_draw_indirect,
        sampler_anisotropy: hardware.sampler_anisotropy,
        fragment_stores_and_atomics: hardware.fragment_stores_and_atomics,
        ..Default::default()
    };

    let handle = instance.handle();
    // Keep the original global dispatch table, including vkCreateInstance.
    // HAL also resolves the KHR aliases via Entry, independently of Instance.
    let private_entry = ash::Entry::from_parts_1_1(
        ash::StaticFn { get_instance_proc_addr: lookup },
        entry.fp_v1_0().clone(),
        entry.fp_v1_1().clone(),
    );
    let mut slot = PROFILE.write();
    if slot.is_some() {
        return Err("the Vulkan bridge is already active".into());
    }
    *slot = Some(Profile { entry, instance, physical, swapchain, core, unknown: None });
    drop(slot);
    let guard = ProfileGuard;
    let private_instance = unsafe { ash::Instance::load(private_entry.static_fn(), handle) };
    let release = Box::new(move || {
        drop(guard);
        log::debug!("[bridge] hal instance released; Godot keeps VkInstance ownership");
    });
    Ok((private_entry, private_instance, release))
}

unsafe extern "system" fn lookup(instance: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction {
    let slot = PROFILE.read();
    let profile = slot.as_ref()?;
    if instance == profile.instance.handle() {
        // Vulkan erases function types for vkGetInstanceProcAddr. Check each
        // signature against ash before returning the corresponding pointer.
        macro_rules! procedure {
            ($function:ident, $ty:ty) => {
                return Some(unsafe { std::mem::transmute::<$ty, unsafe extern "system" fn()>($function) })
            };
        }
        match unsafe { CStr::from_ptr(name) }.to_bytes() {
            b"vkEnumerateDeviceExtensionProperties" => procedure!(extensions, vk::PFN_vkEnumerateDeviceExtensionProperties),
            b"vkGetPhysicalDeviceProperties" => procedure!(properties, vk::PFN_vkGetPhysicalDeviceProperties),
            b"vkGetPhysicalDeviceProperties2" | b"vkGetPhysicalDeviceProperties2KHR" => procedure!(properties2, vk::PFN_vkGetPhysicalDeviceProperties2),
            b"vkGetPhysicalDeviceFeatures" => procedure!(features, vk::PFN_vkGetPhysicalDeviceFeatures),
            b"vkGetPhysicalDeviceFeatures2" | b"vkGetPhysicalDeviceFeatures2KHR" => procedure!(features2, vk::PFN_vkGetPhysicalDeviceFeatures2),
            _ => {}
        }
    }
    unsafe { profile.entry.get_instance_proc_addr(instance, name) }
}

unsafe extern "system" fn extensions(
    device: vk::PhysicalDevice,
    layer: *const c_char,
    count: *mut u32,
    output: *mut vk::ExtensionProperties,
) -> vk::Result {
    let slot = PROFILE.read();
    let Some(p) = slot.as_ref() else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    unsafe {
        if device != p.physical || !layer.is_null() {
            return (p.instance.fp_v1_0().enumerate_device_extension_properties)(device, layer, count, output);
        }
        if !output.is_null() {
            if *count == 0 {
                return vk::Result::INCOMPLETE;
            }
            output.write(p.swapchain);
        }
        *count = 1;
    }
    vk::Result::SUCCESS
}

unsafe extern "system" fn properties(device: vk::PhysicalDevice, out: *mut vk::PhysicalDeviceProperties) {
    if let Some(p) = PROFILE.read().as_ref() {
        unsafe {
            (p.instance.fp_v1_0().get_physical_device_properties)(device, out);
            if device == p.physical {
                (*out).api_version = API;
            }
        }
    }
}

unsafe extern "system" fn properties2(device: vk::PhysicalDevice, out: *mut vk::PhysicalDeviceProperties2<'_>) {
    if let Some(p) = PROFILE.read().as_ref() {
        unsafe {
            (p.instance.fp_v1_1().get_physical_device_properties2)(device, out);
            if device == p.physical {
                (*out).properties.api_version = API;
            }
        }
    }
}

unsafe extern "system" fn features(device: vk::PhysicalDevice, out: *mut vk::PhysicalDeviceFeatures) {
    if let Some(p) = PROFILE.read().as_ref() {
        if device == p.physical {
            unsafe { out.write(p.core) };
        } else {
            unsafe { (p.instance.fp_v1_0().get_physical_device_features)(device, out) };
        }
    }
}

unsafe extern "system" fn features2(device: vk::PhysicalDevice, out: *mut vk::PhysicalDeviceFeatures2<'_>) {
    let mut slot = PROFILE.write();
    let Some(p) = slot.as_mut() else { return };
    unsafe {
        if device != p.physical {
            return (p.instance.fp_v1_1().get_physical_device_features2)(device, out);
        }
        (*out).features = p.core;
        // Advertise no optional feature bits. Keep the caller's chain intact.
        let mut link = (*out).p_next.cast::<vk::BaseOutStructure>();
        while !link.is_null() {
            let next = (*link).p_next;
            macro_rules! clear {
                ($ty:ty) => {{
                    let mut value = <$ty>::default();
                    value.p_next = next.cast();
                    link.cast::<$ty>().write(value);
                }};
            }
            match (*link).s_type {
                vk::StructureType::PHYSICAL_DEVICE_MULTIVIEW_FEATURES => clear!(vk::PhysicalDeviceMultiviewFeatures),
                vk::StructureType::PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES => clear!(vk::PhysicalDeviceSamplerYcbcrConversionFeatures),
                vk::StructureType::PHYSICAL_DEVICE_SHADER_ATOMIC_INT64_FEATURES => clear!(vk::PhysicalDeviceShaderAtomicInt64Features),
                vk::StructureType::PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES => clear!(vk::PhysicalDeviceShaderFloat16Int8Features),
                vk::StructureType::PHYSICAL_DEVICE_VULKAN_MEMORY_MODEL_FEATURES => clear!(vk::PhysicalDeviceVulkanMemoryModelFeatures),
                vk::StructureType::PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES => clear!(vk::PhysicalDeviceShaderDrawParametersFeatures),
                other => p.unknown = Some(other),
            }
            link = next;
        }
    }
}

/// Check the actual creation request, including HAL's internal features even
/// when the application has requested no optional wgpu features.
pub(super) fn check_device(adapter: &wgpu_hal::vulkan::Adapter) -> Result<Vec<&'static CStr>, String> {
    let enabled = adapter.required_device_extensions(wgpu::Features::empty());
    let mut requested = adapter.physical_device_features(&enabled, wgpu::Features::empty());
    let slot = PROFILE.read();
    let p = slot.as_ref().ok_or("missing Vulkan capability profile")?;
    if let Some(kind) = p.unknown {
        return Err(format!("unsupported Vulkan feature query: {kind:?}"));
    }
    if enabled != [ash::khr::swapchain::NAME]
        || adapter.raw_physical_device() != p.physical
        || adapter.physical_device_capabilities().properties().api_version != API
    {
        return Err(format!("unexpected HAL device requirements: {enabled:?}"));
    }

    // VkPhysicalDeviceFeatures is a C struct consisting solely of 55 VkBool32s.
    const _: () = assert!(size_of::<vk::PhysicalDeviceFeatures>() == size_of::<[vk::Bool32; 55]>());
    let bits = |f: vk::PhysicalDeviceFeatures| unsafe {
        std::mem::transmute::<vk::PhysicalDeviceFeatures, [vk::Bool32; 55]>(f)
    };
    if bits(requested.get_core()).iter().zip(bits(p.core)).any(|(&need, have)| need > have) {
        return Err("HAL requires core Vulkan features outside the Godot profile".into());
    }

    // HAL includes some promoted structures even when all their bits are off.
    let info = requested.add_to_device_create(vk::DeviceCreateInfo::default());
    let mut link = info.p_next.cast::<vk::BaseInStructure>();
    while !link.is_null() {
        // The chain is owned by `requested`; sType identifies the exact struct.
        unsafe {
            let kind = (*link).s_type;
            let supported = match kind {
                vk::StructureType::PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES => {
                    (*link.cast::<vk::PhysicalDeviceTimelineSemaphoreFeatures>()).timeline_semaphore == 0
                }
                vk::StructureType::PHYSICAL_DEVICE_MULTIVIEW_FEATURES => {
                    let f = &*link.cast::<vk::PhysicalDeviceMultiviewFeatures>();
                    f.multiview | f.multiview_geometry_shader | f.multiview_tessellation_shader == 0
                }
                vk::StructureType::PHYSICAL_DEVICE_SHADER_ATOMIC_INT64_FEATURES => {
                    let f = &*link.cast::<vk::PhysicalDeviceShaderAtomicInt64Features>();
                    f.shader_buffer_int64_atomics | f.shader_shared_int64_atomics == 0
                }
                vk::StructureType::PHYSICAL_DEVICE_VULKAN_MEMORY_MODEL_FEATURES => {
                    let f = &*link.cast::<vk::PhysicalDeviceVulkanMemoryModelFeatures>();
                    f.vulkan_memory_model | f.vulkan_memory_model_device_scope | f.vulkan_memory_model_availability_visibility_chains == 0
                }
                vk::StructureType::PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES => {
                    (*link.cast::<vk::PhysicalDeviceShaderDrawParametersFeatures>()).shader_draw_parameters == 0
                }
                _ => false,
            };
            if !supported {
                return Err(format!("unsupported HAL Vulkan feature request: {kind:?}"));
            }
            link = (*link).p_next;
        }
    }
    Ok(enabled)
}
