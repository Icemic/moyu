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
//! - a registered texture needs one RD registration per consumer expectation: the 2D
//!   canvas samples it as UNORM, a 3D material albedo wants an sRGB view;
//! - the frame texture must stay in `SHADER_READ_ONLY_OPTIMAL` when the engine hands it
//!   over, which the engine's frame output already does;
//! - after a resize, the previous texture stays alive until Godot confirms the rebind;
//! - the RD texture RIDs are freed only after every consumer dropped the texture.

mod bridge;
mod engine;
mod handles;
mod output;
mod window_system;

use godot::prelude::*;

struct MoyuGodot;

#[gdextension]
unsafe impl ExtensionLibrary for MoyuGodot {}
