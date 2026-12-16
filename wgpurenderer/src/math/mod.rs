//! CPU-side spatial math. Nothing here knows about buffers or bindings.
//!
//! See `docs/07-math.md`.

pub mod camera;
pub mod transform;

pub use camera::Camera;
pub use transform::Transform;
