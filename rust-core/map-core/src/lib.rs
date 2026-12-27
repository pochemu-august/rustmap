//! Core data structures for RustMap3D.
//!
//! This crate is pure, safe Rust with no I/O. It defines the shared vocabulary used by
//! the generator (`map-gen`), the mesher (`map-mesh`) and the C-ABI bridge (`map-ffi`):
//! world coordinates, dimensions, player state, compact paletted chunk sections, binary
//! batch wire encoding, top-surface extraction, and bounded LRU caching.

pub mod cache;
pub mod chunk;
pub mod coords;
pub mod dimension;
pub mod player;
pub mod surface;
pub mod wire;

pub use cache::{CacheStats, ChunkKey, NeighborSurfaces, ResidentChunk, UpsertOutcome, WorldCache};
pub use chunk::{
    ChunkData, ChunkError, ChunkSection, MAT_FLUID, MAT_VISIBLE, MAX_LIGHT_LEVEL,
    PACKED_LIGHT_BYTES, SECTION_AREA, SECTION_EDGE, SECTION_VOLUME, SectionLight, SectionVoxels,
    VoxelMaterial, voxel_index,
};
pub use coords::{BlockPos, COORD_LIMIT, ChunkPos, CoordError, RegionPos};
pub use dimension::{Dimension, HeightRange};
pub use player::{Facing, PlayerState, PlayerSummary, normalize_yaw};
pub use surface::{COLUMN_VOID_Y, SurfaceChunk, SurfaceColumn, extract_surface};
pub use wire::{
    BATCH_MAGIC, MAX_BATCH_CHUNKS, MAX_SECTIONS_PER_CHUNK, WIRE_VERSION, WireError,
    decode_chunk_batch, encode_chunk_batch,
};
