//! Extraction of the native driver resources Godot exposes through
//! `RenderingDevice::get_driver_resource`.
//!
//! Source of truth for the mapping: Godot's `rendering_device_driver_vulkan.cpp`,
//! `get_resource_native_handle`. Only the resources listed there as raw Vulkan objects
//! may be cast; `DRIVER_RESOURCE_BUFFER` and friends return Godot-internal pointers.

use godot::classes::rendering_device::DriverResource;
use godot::classes::RenderingDevice;
use godot::prelude::*;

/// The handles of Godot's own Vulkan objects. All of them are owned by Godot: the bridge
/// borrows them and must never destroy them.
pub struct RawHandles {
    pub instance: u64,
    pub physical_device: u64,
    pub device: u64,
    pub queue: u64,
    pub queue_family: u32,
}

/// Reads one driver resource with the "not applicable" RID.
fn resource(rd: &Gd<RenderingDevice>, resource: DriverResource) -> u64 {
    rd.get_driver_resource(resource, Rid::new(0), 0)
}

/// Only call on the rendering thread after checking the Vulkan backend.
pub fn query(rd: &Gd<RenderingDevice>) -> Result<RawHandles, String> {
    let handles = RawHandles {
        instance: resource(rd, DriverResource::TOPMOST_OBJECT),
        physical_device: resource(rd, DriverResource::PHYSICAL_DEVICE),
        device: resource(rd, DriverResource::LOGICAL_DEVICE),
        queue: resource(rd, DriverResource::COMMAND_QUEUE),
        // Godot's Vulkan driver already converts its internal ID to a zero-based index.
        queue_family: resource(rd, DriverResource::QUEUE_FAMILY)
            .try_into()
            .map_err(|_| "invalid Vulkan queue family")?,
    };
    if [handles.instance, handles.physical_device, handles.device, handles.queue].contains(&0) {
        return Err("Godot did not expose all required Vulkan handles".into());
    }
    Ok(handles)
}
