//! Godot extension for the Moyu engine.
//!
//! The engine runs inside a Godot process: the engine node takes the device Godot already
//! renders with, bridges it into wgpu, feeds the engine its frames and hands the finished
//! frames back as a Godot texture. Because the frames never leave the device, they can be
//! displayed in 2D next to Godot's own content or sampled by 3D materials.
//!
//! Runtime requirements for sharing the device and frame texture:
//!
//! - the engine's frames must be submitted on the same thread that submits Godot's, so
//!   the engine renders inline from `_process` instead of on its own render thread;
//! - Godot owns one RD image with linear and sRGB views. wgpu borrows that image
//!   only after Godot has submitted its initialization on the shared queue;
//! - the engine hands each frame back in SHADER_READ_ONLY_OPTIMAL, including after
//!   copying a screenshot;
//! - the host retires an old RID only after the scene has switched textures and
//!   wgpu has released the image. Godot tracks its own in-flight frames.

mod bridge;
mod editor;
mod engine;
mod handles;
mod output;
mod project;
mod window_system;

use godot::prelude::*;

struct MoyuGodot;

#[gdextension]
unsafe impl ExtensionLibrary for MoyuGodot {}
