//! 3D mesh buffers, LOD downsampling, greedy surface meshing, and player marker geometry.

pub mod buffer;
pub mod lod;
pub mod marker;
pub mod mesher;

pub use buffer::{MeshBuffer, MeshError, VERTEX_STRIDE, Vertex, pack_rgba};
pub use lod::{LodCell, LodGrid, LodLevel};
pub use marker::build_player_marker;
pub use mesher::{MeshOptions, UnloadedBorderPolicy, build_surface_mesh};
