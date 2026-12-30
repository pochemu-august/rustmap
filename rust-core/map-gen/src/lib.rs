//! Exact Minecraft 26.4.1 seed-based biome generator (Overworld, Nether, The End) and Chunkbase
//! color palette.

pub mod biome_colors;
pub mod biome_table;
pub mod climate;
pub mod rng;
pub mod rtree;
pub mod seed;
pub mod splines;
pub mod structures;
pub mod tiles;
pub mod vanilla_noise;

pub use biome_colors::{biome_name, biome_rgb, is_water_biome};
pub use climate::{BiomeSample, WorldBiomeGenerator};
pub use seed::{WorldSeed, splitmix64};
pub use structures::{
    ALL_STRUCTURES_MASK, StructureCache, StructureKind, StructurePin, find_nearest_biome,
    find_nearest_structure, find_structures_cached, find_structures_in_bounds, is_slime_chunk,
};
pub use tiles::{
    DEFAULT_MAX_CACHED_TILES, MAX_ZOOM_LEVEL, MapTile, TILE_SIZE, TileCache, TileKey,
    generate_tile, sample_tiles_with_fallback, select_zoom_level,
};
