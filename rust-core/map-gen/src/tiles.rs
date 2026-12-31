//! Non-blocking asynchronous tiled 2D biome atlas with quart deduplication, parent-tile
//! fallback, and bounded LRU caching across `[-30_000_000, +30_000_000]`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use map_core::Dimension;
use rayon::prelude::*;

use crate::biome_colors::{biome_rgb, is_water_biome};
use crate::biome_table::BIOME_THE_END;
use crate::climate::{BiomeSample, WorldBiomeGenerator};
use crate::terrain::generate_terrain_tile;

/// Side length of each cached RGBA8 map tile in pixels (`128 x 128 x 4 = 64 KiB`).
pub const TILE_SIZE: usize = 128;
/// Maximum supported zoom level (`step = 1 << zoom_level` blocks/pixel, up to 64 b/px = 8192 bl/tile).
pub const MAX_ZOOM_LEVEL: u8 = 6;
/// Default maximum cached tiles in RAM (`2048 * 64 KiB = 128 MiB`).
pub const DEFAULT_MAX_CACHED_TILES: usize = 2048;

/// Visual rendering style for seed-map tiles.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TileStyle {
    /// Classic flat biome palette with gentle relief & biome border outlines (Chunkbase style).
    #[default]
    Biome = 0,
    /// Realistic top-down surface view with bathymetry, icebergs, beaches, cliffs & forest canopies.
    Terrain = 1,
}

/// Unique key for a tile in the infinite 2D biome/terrain atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// Dimension id.
    pub dimension: Dimension,
    /// Visual style (`Biome` or `Terrain`).
    pub style: TileStyle,
    /// Power-of-two blocks-per-pixel level (`0..=6` => `1..=64` blocks/pixel).
    pub zoom_level: u8,
    /// Tile X index (`world_min_x = tile_x * TILE_SIZE * (1 << zoom_level)`).
    pub tile_x: i32,
    /// Tile Z index (`world_min_z = tile_z * TILE_SIZE * (1 << zoom_level)`).
    pub tile_z: i32,
}

/// Duration (seconds) over which newly rendered tiles crossfade smoothly onto the map.
const TILE_FADE_SECS: f32 = 0.22;

/// Pre-rendered `TILE_SIZE x TILE_SIZE` RGBA8 tile (`alpha = 255`) with arrival timestamp for
/// smooth crossfade animation.
#[derive(Debug, Clone)]
pub struct MapTile {
    /// Tightly packed RGBA8 pixel data (`TILE_SIZE * TILE_SIZE * 4` bytes).
    pub rgba: Vec<u8>,
    /// Timestamp when this tile became visible in the cache.
    pub arrived_at: Instant,
}

/// Generates a single `TILE_SIZE x TILE_SIZE` RGBA8 tile with quart deduplication (up to 16x
/// faster on zoom 0 and 4x faster on zoom 1) and topographic relief shading.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
pub fn generate_tile(biome_gen: &WorldBiomeGenerator, key: TileKey) -> MapTile {
    let zoom = key.zoom_level.min(MAX_ZOOM_LEVEL);
    if key.style == TileStyle::Terrain {
        return MapTile {
            rgba: generate_terrain_tile(biome_gen, key.dimension, zoom, key.tile_x, key.tile_z),
            arrived_at: Instant::now(),
        };
    }
    let step = 1i64 << zoom;
    let tile_span = (TILE_SIZE as i64) * step;
    let base_x = i64::from(key.tile_x) * tile_span;
    let base_z = i64::from(key.tile_z) * tile_span;

    let mut biomes = vec![0u16; TILE_SIZE * TILE_SIZE];
    let mut reliefs = vec![0.0_f32; TILE_SIZE * TILE_SIZE];

    // Minecraft biomes are quantized to 4x4 block quarts.
    // On zoom 0 (step=1): 32x32 samples -> 4x4 pixels each (16x speedup).
    // On zoom 1..=6: 64x64 samples -> 2x2 pixels each (4x speedup, crisp and ultra-fast!).
    let px_per_sample = if zoom == 0 { 4usize } else { 2usize };
    let sample_count = TILE_SIZE / px_per_sample;
    for sy in 0..sample_count {
        let wz =
            (base_z + ((sy * px_per_sample) as i64) * step).clamp(-30_000_000, 30_000_000) as i32;
        for sx in 0..sample_count {
            let wx = (base_x + ((sx * px_per_sample) as i64) * step).clamp(-30_000_000, 30_000_000)
                as i32;
            let sample = biome_gen.sample_block(key.dimension, wx, wz);
            fill_quart_block(
                &mut biomes,
                &mut reliefs,
                sx * px_per_sample,
                sy * px_per_sample,
                px_per_sample,
                sample,
            );
        }
    }

    let mut rgba = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    let grad_step = px_per_sample;

    for py in 0..TILE_SIZE {
        let row_off = py * TILE_SIZE;
        let nw_row = py.saturating_sub(grad_step) * TILE_SIZE;
        let world_z = base_z + (py as i64) * step;
        for px in 0..TILE_SIZE {
            let idx = row_off + px;
            let biome_id = biomes[idx];
            let [r, g, b] = if key.dimension == Dimension::End && biome_id == BIOME_THE_END {
                // In The End, biome `the_end` spans r <= 1024 blocks, but only the central dragon
                // island (r <= ~110) is solid land; 110 < r < 1024 is the inner void ring.
                let world_x = base_x + (px as i64) * step;
                let dist_sq = world_x
                    .saturating_mul(world_x)
                    .saturating_add(world_z.saturating_mul(world_z));
                if dist_sq <= 112 * 112 {
                    [224, 218, 156]
                } else if (1008 * 1008..=1024 * 1024).contains(&dist_sq) {
                    [44, 36, 68]
                } else {
                    [24, 20, 38]
                }
            } else {
                biome_rgb(biome_id)
            };

            let mult = if is_water_biome(biome_id) {
                // Clean, calm water without noisy shading artifacts.
                1.0_f32
            } else {
                let nw_idx = nw_row + px.saturating_sub(grad_step);
                let slope = (reliefs[idx] - reliefs[nw_idx]).clamp(-0.35, 0.35);
                let alt_tint = (reliefs[idx] * 0.06).clamp(-0.08, 0.10);
                let shade = (1.0 + slope * 0.85 + alt_tint).clamp(0.78, 1.20);
                let mut border = 1.0_f32;
                if px > 0 && biomes[idx - 1] != biome_id {
                    border *= 0.93;
                }
                if py > 0 && biomes[idx - TILE_SIZE] != biome_id {
                    border *= 0.93;
                }
                shade * border
            };

            let out = idx * 4;
            rgba[out] = (f32::from(r) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 1] = (f32::from(g) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 2] = (f32::from(b) * mult).clamp(0.0, 255.0) as u8;
            rgba[out + 3] = 255;
        }
    }

    MapTile {
        rgba,
        arrived_at: Instant::now(),
    }
}

#[inline]
fn fill_quart_block(
    biomes: &mut [u16],
    reliefs: &mut [f32],
    x0: usize,
    y0: usize,
    size: usize,
    sample: BiomeSample,
) {
    for dy in 0..size {
        let row = (y0 + dy) * TILE_SIZE + x0;
        for dx in 0..size {
            biomes[row + dx] = sample.biome_id;
            reliefs[row + dx] = sample.relief;
        }
    }
}

struct WorkerJob {
    generation: u64,
    biome_gen: Arc<WorldBiomeGenerator>,
    keys: Vec<TileKey>,
}

struct CompletedBatch {
    generation: u64,
    tiles: Vec<(TileKey, MapTile)>,
}

struct SharedQueue {
    pending: Option<WorkerJob>,
    shutdown: bool,
}

/// Non-blocking LRU cache of 2D biome tiles backed by a dedicated background `rayon` worker.
///
/// The render thread never blocks on tile generation: missing tiles are queued asynchronously and
/// superseded automatically when the user pans or zooms quickly, while [`TileCache::sample_pixel`]
/// seamlessly falls back to any cached coarser parent tile so the screen never flashes blank.
pub struct TileCache {
    max_tiles: usize,
    tiles: HashMap<TileKey, MapTile>,
    lru: VecDeque<TileKey>,
    in_flight: HashSet<TileKey>,
    generation: Arc<AtomicU64>,
    queue: Arc<(Mutex<SharedQueue>, Condvar)>,
    completed_rx: Receiver<CompletedBatch>,
    worker: Option<JoinHandle<()>>,
    last_arrival: Option<Instant>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl std::fmt::Debug for TileCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileCache")
            .field("max_tiles", &self.max_tiles)
            .field("cached_tiles", &self.tiles.len())
            .field("in_flight", &self.in_flight.len())
            .finish_non_exhaustive()
    }
}

impl TileCache {
    /// Creates a new asynchronous tile cache holding at most `max_tiles` tiles in RAM.
    pub fn new(max_tiles: usize) -> Self {
        let cap = max_tiles.max(32);
        let generation = Arc::new(AtomicU64::new(1));
        let queue = Arc::new((
            Mutex::new(SharedQueue {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = mpsc::channel();

        let worker = spawn_worker(Arc::clone(&generation), Arc::clone(&queue), tx);

        Self {
            max_tiles: cap,
            tiles: HashMap::with_capacity(cap),
            lru: VecDeque::with_capacity(cap),
            in_flight: HashSet::new(),
            generation,
            queue,
            completed_rx: rx,
            worker: Some(worker),
            last_arrival: None,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Clears all cached tiles and cancels any obsolete background work (e.g. seed change).
    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.tiles.clear();
        self.lru.clear();
        self.in_flight.clear();
        while self.completed_rx.try_recv().is_ok() {}
        if let Ok(mut guard) = self.queue.0.lock() {
            guard.pending = None;
        }
    }

    /// Drains any completed tiles from the background worker without blocking.
    /// Returns the number of newly integrated tiles.
    pub fn poll_completed(&mut self) -> usize {
        let current_gen = self.generation.load(Ordering::SeqCst);
        let now = Instant::now();
        let mut added = 0usize;
        while let Ok(batch) = self.completed_rx.try_recv() {
            if batch.generation != current_gen {
                continue;
            }
            for (key, mut tile) in batch.tiles {
                tile.arrived_at = now;
                self.in_flight.remove(&key);
                if self.tiles.insert(key, tile).is_none() {
                    self.lru.push_back(key);
                }
                added += 1;
                self.last_arrival = Some(now);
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
        }
        added
    }

    /// Requests missing tiles asynchronously without blocking the caller.
    /// Supersedes any older unstarted viewport request so rapid pan/zoom stays responsive.
    pub fn request_visible_async(
        &mut self,
        biome_gen: &Arc<WorldBiomeGenerator>,
        needed: &[TileKey],
    ) -> usize {
        let mut missing = Vec::new();
        for &key in needed {
            if self.tiles.contains_key(&key) {
                self.hits += 1;
            } else {
                self.misses += 1;
                if !self.in_flight.contains(&key) {
                    missing.push(key);
                }
            }
        }
        if missing.is_empty() {
            return 0;
        }

        // Replace any stale queued job with a well-sized batch (32 tiles) to saturate all rayon
        // worker cores while delivering smooth incremental updates during fast WASD panning.
        let batch_len = missing.len().min(32);
        missing.truncate(batch_len);
        for &k in &missing {
            self.in_flight.insert(k);
        }

        let current_gen = self.generation.load(Ordering::SeqCst);
        if let Ok(mut guard) = self.queue.0.lock() {
            // If an older unstarted job is replaced, clear its in-flight markers so those tiles
            // can be requested again if the user pans back.
            if let Some(old_job) = guard.pending.take() {
                for old_k in old_job.keys {
                    if !missing.contains(&old_k) {
                        self.in_flight.remove(&old_k);
                    }
                }
            }
            guard.pending = Some(WorkerJob {
                generation: current_gen,
                biome_gen: Arc::clone(biome_gen),
                keys: missing,
            });
            self.queue.1.notify_one();
        }
        batch_len
    }

    /// Synchronous parallel helper used by tests or initial cold-start warmup.
    pub fn ensure_visible_sync(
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
            self.in_flight.remove(&key);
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

    /// Read-only view of resident tiles (`Sync`, safe to share across `rayon` compositor threads).
    #[inline]
    pub fn tiles_map(&self) -> &HashMap<TileKey, MapTile> {
        &self.tiles
    }

    /// Samples an RGBA8 pixel at world block `(wx, wz)` for `(style, zoom_level)`, seamlessly
    /// falling back to any cached coarser parent tile (`zoom_level + 1..=MAX_ZOOM_LEVEL`).
    #[inline]
    pub fn sample_pixel_with_fallback(
        &self,
        dimension: Dimension,
        style: TileStyle,
        zoom_level: u8,
        wx: i64,
        wz: i64,
    ) -> [u8; 4] {
        sample_tiles_with_fallback(
            &self.tiles,
            dimension,
            style,
            zoom_level,
            wx,
            wz,
            Instant::now(),
        )
    }

    /// Number of tiles currently resident in RAM.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether the tile cache is empty.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Number of tiles currently queued/rendering in background or actively crossfading.
    pub fn pending_count(&self) -> usize {
        let fading = usize::from(
            self.last_arrival
                .is_some_and(|t| t.elapsed().as_secs_f32() < TILE_FADE_SECS),
        );
        self.in_flight.len() + fading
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
}

impl Drop for TileCache {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.queue.0.lock() {
            guard.shutdown = true;
            guard.pending = None;
            self.queue.1.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn spawn_worker(
    generation: Arc<AtomicU64>,
    queue: Arc<(Mutex<SharedQueue>, Condvar)>,
    tx: Sender<CompletedBatch>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("rustmap-tile-worker".to_owned())
        .spawn(move || {
            loop {
                let job = {
                    let Ok(mut guard) = queue.0.lock() else {
                        return;
                    };
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = match queue.1.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                    if guard.shutdown {
                        return;
                    }
                    guard.pending.take()
                };

                let Some(job) = job else {
                    continue;
                };
                if job.generation != generation.load(Ordering::SeqCst) {
                    continue;
                }

                // Generate small chunks of 8 tiles at a time so results stream in smoothly.
                for chunk in job.keys.chunks(8) {
                    if job.generation != generation.load(Ordering::SeqCst) {
                        break;
                    }
                    let tiles: Vec<(TileKey, MapTile)> = chunk
                        .par_iter()
                        .map(|&k| (k, generate_tile(&job.biome_gen, k)))
                        .collect();
                    if tx
                        .send(CompletedBatch {
                            generation: job.generation,
                            tiles,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        })
        .expect("failed to spawn rustmap tile worker thread")
}

/// Samples an RGBA8 pixel from a `Sync` tile map with automatic coarser parent-tile fallback and
/// smooth 220ms crossfade when a freshly generated tile arrives.
#[inline]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
pub fn sample_tiles_with_fallback<S: std::hash::BuildHasher>(
    tiles: &HashMap<TileKey, MapTile, S>,
    dimension: Dimension,
    style: TileStyle,
    zoom_level: u8,
    wx: i64,
    wz: i64,
    now: Instant,
) -> [u8; 4] {
    for z in zoom_level..=MAX_ZOOM_LEVEL {
        let step = 1i64 << z;
        let span = (TILE_SIZE as i64) * step;
        let tx = wx.div_euclid(span) as i32;
        let tz = wz.div_euclid(span) as i32;
        let key = TileKey {
            dimension,
            style,
            zoom_level: z,
            tile_x: tx,
            tile_z: tz,
        };
        if let Some(tile) = tiles.get(&key) {
            let cur = sample_tile_pixel(tile, z, zoom_level, wx, wz);
            let elapsed = now.saturating_duration_since(tile.arrived_at).as_secs_f32();
            if elapsed < TILE_FADE_SECS {
                let t = (elapsed / TILE_FADE_SECS).clamp(0.0, 1.0);
                let ease = t * t * (3.0 - 2.0 * t);
                let bg = sample_parent_raw(tiles, dimension, style, z + 1, zoom_level, wx, wz);
                let inv = 1.0 - ease;
                return [
                    (f32::from(bg[0]) * inv + f32::from(cur[0]) * ease) as u8,
                    (f32::from(bg[1]) * inv + f32::from(cur[1]) * ease) as u8,
                    (f32::from(bg[2]) * inv + f32::from(cur[2]) * ease) as u8,
                    255,
                ];
            }
            return [cur[0], cur[1], cur[2], 255];
        }
    }
    [14, 20, 34, 255]
}

/// Samples `[R, G, B]` inside `tile` at zoom `z`. When `z > target_zoom` (upscaling a coarser LOD
/// parent tile while finer tiles stream in), applies smooth within-tile bilinear filtering so
/// zoom transitions look crisp and progressive instead of blocky.
#[inline]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn sample_tile_pixel(tile: &MapTile, z: u8, target_zoom: u8, wx: i64, wz: i64) -> [u8; 3] {
    if z <= target_zoom || z == 0 {
        let px = ((wx >> u32::from(z)) & 127) as usize;
        let py = ((wz >> u32::from(z)) & 127) as usize;
        let off = (py * TILE_SIZE + px) * 4;
        return [tile.rgba[off], tile.rgba[off + 1], tile.rgba[off + 2]];
    }
    let step_mask = (1i64 << z) - 1;
    let inv_step = 1.0 / ((1u32 << z) as f32);
    let px0 = ((wx >> u32::from(z)) & 127) as usize;
    let py0 = ((wz >> u32::from(z)) & 127) as usize;
    let px1 = (px0 + 1).min(TILE_SIZE - 1);
    let py1 = (py0 + 1).min(TILE_SIZE - 1);
    let fx = ((wx & step_mask) as f32) * inv_step;
    let fy = ((wz & step_mask) as f32) * inv_step;

    let o00 = (py0 * TILE_SIZE + px0) * 4;
    let o10 = (py0 * TILE_SIZE + px1) * 4;
    let o01 = (py1 * TILE_SIZE + px0) * 4;
    let o11 = (py1 * TILE_SIZE + px1) * 4;

    let mut out = [0u8; 3];
    for (c, slot) in out.iter_mut().enumerate() {
        let a = f32::from(tile.rgba[o00 + c])
            + (f32::from(tile.rgba[o10 + c]) - f32::from(tile.rgba[o00 + c])) * fx;
        let b = f32::from(tile.rgba[o01 + c])
            + (f32::from(tile.rgba[o11 + c]) - f32::from(tile.rgba[o01 + c])) * fx;
        *slot = (a + (b - a) * fy) as u8;
    }
    out
}

#[inline]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
fn sample_parent_raw<S: std::hash::BuildHasher>(
    tiles: &HashMap<TileKey, MapTile, S>,
    dimension: Dimension,
    style: TileStyle,
    start_zoom: u8,
    target_zoom: u8,
    wx: i64,
    wz: i64,
) -> [u8; 3] {
    for z in start_zoom..=MAX_ZOOM_LEVEL {
        let step = 1i64 << z;
        let span = (TILE_SIZE as i64) * step;
        let key = TileKey {
            dimension,
            style,
            zoom_level: z,
            tile_x: wx.div_euclid(span) as i32,
            tile_z: wz.div_euclid(span) as i32,
        };
        if let Some(tile) = tiles.get(&key) {
            return sample_tile_pixel(tile, z, target_zoom, wx, wz);
        }
    }
    [14, 20, 34]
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

#[derive(Clone, Copy)]
enum RowTileState<'a> {
    Empty,
    Solid {
        z: u8,
        tile: &'a MapTile,
    },
    Fading {
        z: u8,
        tile: &'a MapTile,
        ease: f32,
        parent: Option<(u8, &'a MapTile)>,
    },
}

/// Division-free scanline sampler for `rm_render_2d_map` that precomputes row `tile_z` / `py`
/// indices across all zoom levels once per scanline and caches `HashMap` lookups across all pixels
/// sharing the same fine `tile_x` (`128+` consecutive pixels).
pub struct TileRowCursor<'a, S = std::collections::hash_map::RandomState> {
    tiles: &'a HashMap<TileKey, MapTile, S>,
    dimension: Dimension,
    style: TileStyle,
    zoom_level: u8,
    wz: i64,
    now: Instant,
    tile_z_by_zoom: [i32; (MAX_ZOOM_LEVEL as usize) + 1],
    row_base_by_zoom: [usize; (MAX_ZOOM_LEVEL as usize) + 1],
    cached_fine_tx: i32,
    state: RowTileState<'a>,
}

impl<S: std::hash::BuildHasher> std::fmt::Debug for TileRowCursor<'_, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileRowCursor")
            .field("dimension", &self.dimension)
            .field("style", &self.style)
            .field("zoom_level", &self.zoom_level)
            .field("cached_fine_tx", &self.cached_fine_tx)
            .finish_non_exhaustive()
    }
}

impl<'a, S: std::hash::BuildHasher> TileRowCursor<'a, S> {
    /// Creates a scanline cursor for fixed `(dimension, style, zoom_level, wz)`.
    #[inline]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(
        tiles: &'a HashMap<TileKey, MapTile, S>,
        dimension: Dimension,
        style: TileStyle,
        zoom_level: u8,
        wz: i64,
        now: Instant,
    ) -> Self {
        let clamped_zoom = zoom_level.min(MAX_ZOOM_LEVEL);
        let mut tile_z_by_zoom = [0i32; (MAX_ZOOM_LEVEL as usize) + 1];
        let mut row_base_by_zoom = [0usize; (MAX_ZOOM_LEVEL as usize) + 1];
        for z in clamped_zoom..=MAX_ZOOM_LEVEL {
            let zi = z as usize;
            tile_z_by_zoom[zi] = (wz >> (7 + u32::from(z))) as i32;
            let py = ((wz >> u32::from(z)) & 127) as usize;
            row_base_by_zoom[zi] = py * TILE_SIZE;
        }
        Self {
            tiles,
            dimension,
            style,
            zoom_level: clamped_zoom,
            wz,
            now,
            tile_z_by_zoom,
            row_base_by_zoom,
            cached_fine_tx: i32::MIN,
            state: RowTileState::Empty,
        }
    }

    /// Samples `[r, g, b]` at world X coordinate `wx` along this scanline, or `[14, 20, 34]` if
    /// no tile at any LOD level is resident yet.
    #[inline]
    pub fn sample_rgb(&mut self, wx: i64) -> [u8; 3] {
        self.sample_rgb_checked(wx).unwrap_or([14, 20, 34])
    }

    /// Samples `Some([r, g, b])` at world X coordinate `wx` if a fine or parent LOD tile is
    /// resident in `tiles`, or `None` if no tile covers `(wx, wz)` yet.
    #[inline]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn sample_rgb_checked(&mut self, wx: i64) -> Option<[u8; 3]> {
        let fine_tx = (wx >> (7 + u32::from(self.zoom_level))) as i32;
        if fine_tx != self.cached_fine_tx {
            self.cached_fine_tx = fine_tx;
            self.state = self.resolve_tile_state(wx);
        }

        match self.state {
            RowTileState::Empty => None,
            RowTileState::Solid { z, tile } => Some(if z == self.zoom_level {
                let px = ((wx >> u32::from(z)) & 127) as usize;
                let off = (self.row_base_by_zoom[z as usize] + px) * 4;
                [tile.rgba[off], tile.rgba[off + 1], tile.rgba[off + 2]]
            } else {
                sample_tile_pixel(tile, z, self.zoom_level, wx, self.wz)
            }),
            RowTileState::Fading {
                z,
                tile,
                ease,
                parent,
            } => {
                let cur = if z == self.zoom_level {
                    let px = ((wx >> u32::from(z)) & 127) as usize;
                    let off = (self.row_base_by_zoom[z as usize] + px) * 4;
                    [tile.rgba[off], tile.rgba[off + 1], tile.rgba[off + 2]]
                } else {
                    sample_tile_pixel(tile, z, self.zoom_level, wx, self.wz)
                };
                let bg = if let Some((pz, ptile)) = parent {
                    sample_tile_pixel(ptile, pz, self.zoom_level, wx, self.wz)
                } else {
                    [14, 20, 34]
                };
                let inv = 1.0 - ease;
                Some([
                    (f32::from(bg[0]) * inv + f32::from(cur[0]) * ease) as u8,
                    (f32::from(bg[1]) * inv + f32::from(cur[1]) * ease) as u8,
                    (f32::from(bg[2]) * inv + f32::from(cur[2]) * ease) as u8,
                ])
            }
        }
    }

    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    fn resolve_tile_state(&self, wx: i64) -> RowTileState<'a> {
        for z in self.zoom_level..=MAX_ZOOM_LEVEL {
            let zi = z as usize;
            let key = TileKey {
                dimension: self.dimension,
                style: self.style,
                zoom_level: z,
                tile_x: (wx >> (7 + u32::from(z))) as i32,
                tile_z: self.tile_z_by_zoom[zi],
            };
            if let Some(tile) = self.tiles.get(&key) {
                let elapsed = self
                    .now
                    .saturating_duration_since(tile.arrived_at)
                    .as_secs_f32();
                if elapsed < TILE_FADE_SECS {
                    let t = (elapsed / TILE_FADE_SECS).clamp(0.0, 1.0);
                    let ease = t * t * (3.0 - 2.0 * t);
                    let mut parent = None;
                    for pz in (z + 1)..=MAX_ZOOM_LEVEL {
                        let pkey = TileKey {
                            dimension: self.dimension,
                            style: self.style,
                            zoom_level: pz,
                            tile_x: (wx >> (7 + u32::from(pz))) as i32,
                            tile_z: self.tile_z_by_zoom[pz as usize],
                        };
                        if let Some(ptile) = self.tiles.get(&pkey) {
                            parent = Some((pz, ptile));
                            break;
                        }
                    }
                    return RowTileState::Fading {
                        z,
                        tile,
                        ease,
                        parent,
                    };
                }
                return RowTileState::Solid { z, tile };
            }
        }
        RowTileState::Empty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn tile_row_cursor_matches_sample_tiles_with_fallback_across_boundaries_and_fades() {
        let biome_gen = WorldBiomeGenerator::new(987_654_321);
        let now = Instant::now();
        let old = now.checked_sub(Duration::from_secs(5)).unwrap_or(now);
        let recent = now.checked_sub(Duration::from_millis(80)).unwrap_or(now);

        let mut map = HashMap::new();
        for style in [TileStyle::Biome, TileStyle::Terrain] {
            // Fine tile at (-1, -1) zoom 1 (fading over zoom 3 parent!)
            let mut fine = generate_tile(
                &biome_gen,
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 1,
                    tile_x: -1,
                    tile_z: -1,
                },
            );
            fine.arrived_at = recent;
            map.insert(
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 1,
                    tile_x: -1,
                    tile_z: -1,
                },
                fine,
            );

            // Solid fine tile at (0, -1) zoom 1
            let mut solid = generate_tile(
                &biome_gen,
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 1,
                    tile_x: 0,
                    tile_z: -1,
                },
            );
            solid.arrived_at = old;
            map.insert(
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 1,
                    tile_x: 0,
                    tile_z: -1,
                },
                solid,
            );

            // Coarser parent tile at (-1, -1) zoom 3 covering negative regions
            let mut parent = generate_tile(
                &biome_gen,
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 3,
                    tile_x: -1,
                    tile_z: -1,
                },
            );
            parent.arrived_at = old;
            map.insert(
                TileKey {
                    dimension: Dimension::Overworld,
                    style,
                    zoom_level: 3,
                    tile_x: -1,
                    tile_z: -1,
                },
                parent,
            );
        }

        for style in [TileStyle::Biome, TileStyle::Terrain] {
            for wz in [-513_i64, -256, -129, -1] {
                let mut cursor = TileRowCursor::new(&map, Dimension::Overworld, style, 1, wz, now);
                for wx in (-600..=300).step_by(3) {
                    let expected = sample_tiles_with_fallback(
                        &map,
                        Dimension::Overworld,
                        style,
                        1,
                        wx,
                        wz,
                        now,
                    );
                    let got = cursor.sample_rgb(wx);
                    assert_eq!(
                        got,
                        [expected[0], expected[1], expected[2]],
                        "mismatch at style={style:?}, wx={wx}, wz={wz}"
                    );
                }
            }
        }
    }
}
