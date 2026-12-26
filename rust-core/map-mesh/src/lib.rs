//! 3D mesh buffers for RustMap3D.
//!
//! Phase 0 provides the GPU-ready vertex format and an index-validated mesh buffer whose
//! memory can be handed to OpenGL without copying. Surface meshing and LOD follow in Phase 1.

pub mod buffer;

pub use buffer::{MeshBuffer, MeshError, VERTEX_STRIDE, Vertex, pack_rgba};
