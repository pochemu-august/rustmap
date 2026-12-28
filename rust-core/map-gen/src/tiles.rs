//! On-demand tiled 2D biome atlas with bounded LRU caching and `rayon` parallel generation.
//!
//! Covers the entire `[-30_000_000, +30_000_000]` Minecraft world without a fixed radius limit:
//! only tiles visible in the viewport are generated and cached.

use std::collections::{HashMap, VecDeque};

use map_core::Dimension;
use rayon::prelude::*;

use crate::biome_colors::{biome_rgb, is_water_biome};
use crate::climate::WorldBiomeGenerator;

/// Side length of each cached RGBA8 map tile in pixels (`128 x 128 x 4 = 64 KiB`).
pub const TILE_SIZE: usize = 128;
/// Maximum supported zoom level (`step = 1 << zoom_level` blocks/pixel, up to 64 b/px = 8192 bl/tile).
pub const MAX_ZOOM_LEVEL: u8 = 6;
/// Default maximum cached tiles in RAM (`384 * 64 KiB = 24 MiB`).
pub const DEFAULT_MAX_CACHED_TILES: usize = 384;

/// Unique key for a tile in the infinite 2D biome atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// Dimension id.
    pub dimension: Dimension,
    /// Power-of-two blocks-per-pixel level (`0..=6` => `1..=64` blocks/pixel).
    pub zoom_level: u8,
    /// Tile X index (`world_min_x = tile_x * TILE_SIZE * (1 << zoom_level)`).
    pub tile_x: i32,
    /// Tile Z index (`world_min_z = tile_z * TILE_SIZE * (1 << zoom_level)`).
    pub tile_z: i32,
}

/// Pre-rendered `TILE_SIZE x TILE_SIZE` RGBA8 tile (`alpha = 255`).
#[derive(Debug, Clone)]
pub struct MapTile {
    /// Tightly packed RGBA8 pixel data (`TILE_SIZE * TILE_SIZE * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Generates a single `TILE_SIZE x TILE_SIZE` RGBA8 tile with Chunkbase-style biome colors and
/// subtle relief hillshading.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
pub fn generate_tile(biome_gen: &WorldBiomeGenerator, key: TileKey) -> MapTile {
    let step = 1i64 << key.zoom_level.min(MAX_ZOOM_LEVEL);
    let tile_span = (TILE_SIZE as i64) * step;
    let base_x = i64::from(key.tile_x) * tile_span;
    let base_z = i64::from(key.tile_z) * tile_span;

    let mut biomes = vec![0u16; TILE_SIZE * TILE_SIZE];
    let mut reliefs = vec![0.0_f32; TILE_SIZE * TILE_SIZE];

    for py in 0..TILE_SIZE {
        let wz = (base_z + (py as i64) * step).clamp(-30_000_000, 30_000_000) as i32;
        let row_off = py * TILE_SIZE;
        for px in 0..TILE_SIZE {
            let wx = (base_x + (px as i64) * step).clamp(-30_000_000, 30_000_000) as i32;
            let sample = biome_gen.sample_block(key.dimension, wx, wz);
            biomes[row_off + px] = sample.biome_id;
            reliefs[row_off + px] = sample.relief;
        }
    }

    let mut rgba = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    for py in 0..TILE_SIZE {
        let row_off = py * TILE_SIZE;
        let nw_row = py.saturating_sub(1) * TILE_SIZE;
        for px in 0..TILE_SIZE {
            let idx = row_off + px;
            let biome_id = biomes[idx];
            let [r, g, b] = biome_rgb(biome_id);

            let nw_idx = nw_row + px.saturating_sub(1);
            let slope = (reliefs[idx] - reliefs[nw_idx]).clamp(-0.35, 0.35);
            let shade = if is_water_biome(biome_id) {
                (1.0 + slope * 0.25).clamp(0.88, 1.12)
            } else {
                (1.0 + slope * 0.95).clamp(0.76, 1.24)
            };

            // Subtle biome-border contrast (darkens 1px border between distinct biomes slightly).
            let mut border = 1.0_f32;
            if px > 0 && biomes[idx - 1] != biome_id {
                border *= 0.92;
            }
            if py > 0 && biomes[idx - TILE_SIZE] != biome_id {
                border *= 0.92;
            }

            let mult = shade * border;
            let out = idx * 4;
            rgba[out] = (f32::from(r) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 1] = (f32::from(g) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 2] = (f32::from(b) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 3] = 255;
        }
    }

    MapTile { rgba }
}

/// Bounded LRU cache of pre-rendered 2D biome tiles.
#[derive(Debug)]
pub struct TileCache {
    max_tiles: usize,
    tiles: HashMap<TileKey, MapTile>,
    lru: VecDeque<TileKey>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl TileCache {
    /// Creates an empty tile cache holding at most `max_tiles` tiles.
    pub fn new(max_tiles: usize) -> Self {
        let cap = max_tiles.max(16);
        Self {
            max_tiles: cap,
            tiles: HashMap::with_capacity(cap),
            lru: VecDeque::with_capacity(cap),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Clears all cached tiles (called when the world seed changes).
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.lru.clear();
    }

    /// Number of tiles currently resident in RAM.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether the tile cache is empty.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Cumulative tile cache hits.
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Cumulative tile cache misses.
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// Cumulative LRU tile evictions.
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Looks up a cached tile without mutating LRU order (safe for `rayon` parallel read).
    #[inline]
    pub fn peek(&self, key: &TileKey) -> Option<&MapTile> {
        self.tiles.get(key)
    }

    /// Ensures up to `max_new` missing tiles from `needed` are generated in parallel via `rayon`
    /// and inserted into the bounded LRU cache.
    pub fn ensure_visible_parallel(
        &mut self,
        biome_gen: &WorldBiomeGenerator,
        needed: &[TileKey],
        max_new: usize,
    ) -> usize {
        let mut missing = Vec::new();
        for &key in needed {
            if self.tiles.contains_key(&key) {
                self.hits += 1;
            } else {
                self.misses += 1;
                if missing.len() < max_new {
                    missing.push(key);
                }
            }
        }
        if missing.is_empty() {
            return 0;
        }

        let generated: Vec<(TileKey, MapTile)> = missing
            .into_par_iter()
            .map(|k| (k, generate_tile(biome_gen, k)))
            .collect();

        let count = generated.len();
        for (key, tile) in generated {
            if self.tiles.insert(key, tile).is_none() {
                self.lru.push_back(key);
            }
            while self.tiles.len() > self.max_tiles {
                if let Some(oldest) = self.lru.pop_front() {
                    if self.tiles.remove(&oldest).is_some() {
                        self.evictions += 1;
                    }
                } else {
                    break;
                }
            }
        }
        count
    }
}

/// Selects the optimal tile `zoom_level` (`0..=6`) for a given `blocks_per_pixel` scale.
#[inline]
pub fn select_zoom_level(blocks_per_pixel: f32) -> u8 {
    if blocks_per_pixel <= 1.5 {
        0
    } else if blocks_per_pixel <= 3.0 {
        1
    } else if blocks_per_pixel <= 6.0 {
        2
    } else if blocks_per_pixel <= 12.0 {
        3
    } else if blocks_per_pixel <= 24.0 {
        4
    } else if blocks_per_pixel <= 48.0 {
        5
    } else {
        6
    }
}
