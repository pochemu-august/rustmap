//! Exact Minecraft 26.4.1 seed-based biome generator (Overworld, Nether, The End) and Chunkbase
//! color palette.

pub mod biome_colors;
pub mod biome_table;
pub mod climate;
pub mod cubiomes_ext;
pub mod rng;
pub mod rtree;
pub mod seed;
pub mod splines;
pub mod structures;
pub mod terrain;
pub mod tiles;
pub mod vanilla_noise;

pub use biome_colors::{biome_name, biome_rgb, is_water_biome};
pub use climate::{BiomeSample, TerrainQuartSample, WorldBiomeGenerator};
pub use cubiomes_ext::{
    VARIANT_ABANDONED_VILLAGE, VARIANT_BEACHED_SHIPWRECK, VARIANT_END_SHIP, VARIANT_IGLOO_BASEMENT,
    VARIANT_MESA_MINESHAFT, VARIANT_PORTAL_GIANT, VARIANT_PORTAL_UNDERGROUND,
    VARIANT_TREASURE_BASTION, estimate_world_spawn,
};
pub use seed::{WorldSeed, splitmix64};
pub use structures::{
    ALL_STRUCTURES_MASK, SURFACE_Y_NONE, StructureCache, StructureKind, StructurePin,
    find_nearest_biome, find_nearest_structure, find_structures_cached, find_structures_in_bounds,
    find_structures_viewport_async, is_slime_chunk,
};
pub use tiles::{
    DEFAULT_MAX_CACHED_TILES, MAX_ZOOM_LEVEL, MapTile, TILE_SIZE, TileCache, TileKey,
    TileRowCursor, TileStyle, generate_tile, sample_tiles_with_fallback, select_zoom_level,
};
