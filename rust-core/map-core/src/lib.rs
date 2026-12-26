//! Core data structures for RustMap3D.
//!
//! This crate is pure, safe Rust with no I/O. It defines the shared vocabulary used by
//! the generator (`map-gen`), the mesher (`map-mesh`) and the C-ABI bridge (`map-ffi`):
//! world coordinates, dimensions and player state.

pub mod coords;
pub mod dimension;
pub mod player;

pub use coords::{BlockPos, COORD_LIMIT, ChunkPos, CoordError, RegionPos};
pub use dimension::{Dimension, HeightRange};
pub use player::{Facing, PlayerState, PlayerSummary, normalize_yaw};
