//! 3D mesh buffers, LOD downsampling, and greedy hidden-face-culled surface meshing.

pub mod buffer;
pub mod lod;
pub mod mesher;

pub use buffer::{MeshBuffer, MeshError, VERTEX_STRIDE, Vertex, pack_rgba};
pub use lod::{LodCell, LodGrid, LodLevel};
pub use mesher::{MeshOptions, UnloadedBorderPolicy, build_surface_mesh};
