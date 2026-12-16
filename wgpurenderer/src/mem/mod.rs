//! Storage for data the GPU reads by index, and the machinery that moves
//! changes from system memory into video memory.
//!
//! See `docs/02-mem.md`.

pub mod handle;
pub mod id_pool;

pub use handle::Handle;
pub use id_pool::IdPool;
