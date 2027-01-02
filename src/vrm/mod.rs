//! VRM models: humanoid 3D characters stored as binary glTF (`.vrm`), in the 0.x or 1.0 format.
//!
//! Everything here follows the public VRM specifications by the VRM Consortium. A model is
//! loaded into plain data ([`model`]), posed by procedural, beat-synced dances, and drawn with
//! OpenGL inside egui.

mod bvh;
mod capture;
mod constraint;
mod fbx;
pub mod dance;
mod gltf;
pub mod humanoid;
pub mod material;
pub(crate) mod mmd;
mod mmd_format;
mod obj;
pub mod model;
pub mod motion;
pub mod performer;
pub mod render;
pub mod rig;
// Renders through EGL, which macOS does not have.
#[cfg(all(test, not(target_os = "macos")))]
pub(crate) mod snapshot;
mod spring;
mod vmd;
mod vrma;

pub use model::Model;
