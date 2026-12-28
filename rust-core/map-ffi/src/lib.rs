//! Panic-safe C-ABI v5 bridge between the Rust 2D seed-map core and Java 25+ FFM.
//!
//! # Architecture (Pure 2D Infinite Atlas)
//! - **Exact Minecraft 26.4.1 biomes** via [`WorldBiomeGenerator`] (`Xoroshiro128++` /
//!   `LegacyRandomSource`, exact `NormalNoise` / `SimplexNoise`, 6D climate R-tree).
//! - **On-demand tiled 2D rendering** across `[-30_000_000, +30_000_000]` with bounded LRU
//!   [`TileCache`] and `rayon` parallel tile generation & compositing.
//! - **Seamless real-chunk overlay** from [`WorldCache`] toggled cleanly at render time.
//! - **Strict FFI ownership:** every allocated context or `Rm3dBytes` buffer has a paired free
//!   function tracked by [`rm3d_live_objects`].

#![allow(unsafe_code)]

use std::fmt::Write as _;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};

use map_core::{ChunkPos, Dimension, PlayerState, PlayerSummary, WorldCache, decode_chunk_batch};
use map_gen::{
    DEFAULT_MAX_CACHED_TILES, TILE_SIZE, TileCache, TileKey, WorldBiomeGenerator, biome_name,
    select_zoom_level,
};
use rayon::prelude::*;

/// Current C-ABI contract version. Incremented on any incompatible ABI change.
pub const RM3D_ABI_VERSION: u32 = 5;

/// Default maximum explored real chunks retained in native RAM.
pub const DEFAULT_WORLD_CACHE_CHUNKS: usize = 8192;

/// Maximum new biome tiles generated in a single frame call (keeps frame times smooth).
const MAX_NEW_TILES_PER_FRAME: usize = 48;

/// Bit 0 of [`Rm3dPlayerInfo::flags`]: set when `block_y` is inside the dimension's build range.
pub const RM3D_FLAG_IN_BUILD_RANGE: u32 = 1 << 0;

/// Returned by [`rm3d_dimension_from_key`] when the registry key is unknown.
pub const RM3D_DIMENSION_UNKNOWN: i32 = -1;
/// Returned by [`rm3d_dimension_from_key`] when the key pointer is null or invalid UTF-8.
pub const RM3D_DIMENSION_INVALID_INPUT: i32 = -2;

static LIVE_OBJECTS: AtomicU64 = AtomicU64::new(0);

/// Status codes returned by fallible C-ABI functions.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rm3dStatus {
    /// Operation succeeded.
    Ok = 0,
    /// A required pointer argument was null.
    NullPointer = 1,
    /// One or more scalar arguments were invalid (NaN, infinity, out-of-range).
    InvalidArgument = 2,
    /// Dimension identifier was outside the valid range.
    UnknownDimension = 3,
    /// A Rust panic was caught at the FFI boundary.
    Panic = 4,
    /// Binary chunk-batch payload failed structural validation.
    CorruptPayload = 5,
}

/// Plain-old-data snapshot of derived player spatial coordinates (`56` bytes, 4-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rm3dPlayerInfo {
    /// Floor block X.
    pub block_x: i32,
    /// Floor block Y.
    pub block_y: i32,
    /// Floor block Z.
    pub block_z: i32,
    /// Chunk X.
    pub chunk_x: i32,
    /// Chunk Z.
    pub chunk_z: i32,
    /// Region X.
    pub region_x: i32,
    /// Region Z.
    pub region_z: i32,
    /// Section Y.
    pub section_y: i32,
    /// Cardinal facing id (`0=S, 1=W, 2=N, 3=E`).
    pub facing: i32,
    /// Dimension id (`0=Overworld, 1=Nether, 2=End`).
    pub dimension: i32,
    /// Bitflags (`RM3D_FLAG_IN_BUILD_RANGE`).
    pub flags: u32,
    /// Monotonic player update counter.
    pub update_count: u32,
    /// Normalized yaw in `[0, 360)`.
    pub yaw: f32,
    /// Clamped pitch in `[-90, 90]`.
    pub pitch: f32,
}

impl Rm3dPlayerInfo {
    fn from_summary(summary: PlayerSummary, update_count: u32) -> Self {
        let flags = if summary.in_build_range {
            RM3D_FLAG_IN_BUILD_RANGE
        } else {
            0
        };
        Self {
            block_x: summary.block.x,
            block_y: summary.block.y,
            block_z: summary.block.z,
            chunk_x: summary.chunk.x,
            chunk_z: summary.chunk.z,
            region_x: summary.region.x,
            region_z: summary.region.z,
            section_y: summary.section_y,
            facing: summary.facing.id(),
            dimension: summary.dimension.id(),
            flags,
            update_count,
            yaw: summary.yaw,
            pitch: summary.pitch,
        }
    }
}

/// Snapshot of explored-chunk and 2D-tile cache statistics (`48` bytes, 8-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rm3dCacheStats {
    /// Explored real chunks currently cached in RAM.
    pub cached_chunks: u32,
    /// Pre-rendered 2D biome tiles currently cached in RAM.
    pub cached_tiles: u32,
    /// Cumulative tile cache hits.
    pub tile_hits: u64,
    /// Cumulative tile cache misses.
    pub tile_misses: u64,
    /// Cumulative tile cache LRU evictions.
    pub tile_evictions: u64,
    /// Cumulative real-chunk LRU evictions.
    pub chunk_evictions: u64,
    /// Reserved for alignment / future counters.
    pub reserved: u64,
}

/// Opaque native context owned by the Java side (`rm3d_context_new` / `rm3d_context_free`).
#[derive(Debug)]
pub struct Rm3dContext {
    last_summary: Option<PlayerSummary>,
    update_count: u32,
    world_cache: WorldCache,
    biome_gen: Option<WorldBiomeGenerator>,
    tile_cache: TileCache,
}

/// Opaque UTF-8 byte buffer allocated by Rust and released via [`rm3d_bytes_free`].
#[derive(Debug)]
pub struct Rm3dBytes {
    data: Box<[u8]>,
}

fn guard<T, F>(fallback: T, f: F) -> T
where
    F: FnOnce() -> T,
{
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

fn alloc_bytes(text: String) -> *mut Rm3dBytes {
    let boxed = Box::new(Rm3dBytes {
        data: text.into_bytes().into_boxed_slice(),
    });
    LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(boxed)
}

/// Returns the C-ABI contract version implemented by this library (`5`).
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_abi_version() -> u32 {
    RM3D_ABI_VERSION
}

/// Returns the number of live heap objects currently owned across the FFI boundary.
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_live_objects() -> u64 {
    LIVE_OBJECTS.load(Ordering::Relaxed)
}

/// Allocates a new native map context. Pair every non-null result with [`rm3d_context_free`].
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_context_new() -> *mut Rm3dContext {
    guard(ptr::null_mut(), || {
        let ctx = Box::new(Rm3dContext {
            last_summary: None,
            update_count: 0,
            world_cache: WorldCache::new(DEFAULT_WORLD_CACHE_CHUNKS),
            biome_gen: None,
            tile_cache: TileCache::new(DEFAULT_MAX_CACHED_TILES),
        });
        LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Box::into_raw(ctx)
    })
}

/// Releases a context allocated by [`rm3d_context_new`]. Passing null is a safe no-op.
///
/// # Safety
///
/// `ctx` must be null or a live pointer from [`rm3d_context_new`] not previously freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_context_free(ctx: *mut Rm3dContext) {
    if ctx.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: `ctx` was allocated by `Box::into_raw` in `rm3d_context_new`.
        let _owned = unsafe { Box::from_raw(ctx) };
        LIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
    });
}

/// Resolves a UTF-8 Minecraft dimension registry key to its stable FFI id (`0..=2`).
///
/// # Safety
///
/// `key_ptr` must be valid for reading `key_len` bytes when `key_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_dimension_from_key(key_ptr: *const u8, key_len: usize) -> i32 {
    guard(RM3D_DIMENSION_INVALID_INPUT, || {
        if key_len == 0 {
            return RM3D_DIMENSION_UNKNOWN;
        }
        if key_ptr.is_null() || isize::try_from(key_len).is_err() {
            return RM3D_DIMENSION_INVALID_INPUT;
        }
        // SAFETY: non-null and within `isize::MAX`.
        let bytes = unsafe { slice::from_raw_parts(key_ptr, key_len) };
        let Ok(key) = std::str::from_utf8(bytes) else {
            return RM3D_DIMENSION_INVALID_INPUT;
        };
        Dimension::from_key(key).map_or(RM3D_DIMENSION_UNKNOWN, Dimension::id)
    })
}

/// Updates player coordinates in `ctx` and writes derived spatial metadata to `out_info`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively. `out_info` must be valid for write.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn rm3d_player_update(
    ctx: *mut Rm3dContext,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    dimension: i32,
    out_info: *mut Rm3dPlayerInfo,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out_info.is_null() {
            return Rm3dStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        let pose = PlayerState {
            x,
            y,
            z,
            yaw,
            pitch,
            dimension,
        };
        let Ok(summary) = pose.summarize() else {
            return Rm3dStatus::InvalidArgument;
        };
        ctx.update_count = ctx.update_count.wrapping_add(1);
        ctx.last_summary = Some(summary);
        let info = Rm3dPlayerInfo::from_summary(summary, ctx.update_count);
        // SAFETY: `out_info` is non-null and writable.
        unsafe { out_info.write_unaligned(info) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Sets or clears the 64-bit world seed for exact vanilla Minecraft 26.4.1 biome generation.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_set_world_seed(
    ctx: *mut Rm3dContext,
    has_seed: u8,
    seed: i64,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if has_seed == 0 {
            if ctx.biome_gen.is_some() {
                ctx.biome_gen = None;
                ctx.tile_cache.clear();
            }
            return Rm3dStatus::Ok;
        }
        if ctx.biome_gen.as_ref().map(WorldBiomeGenerator::seed) != Some(seed) {
            ctx.biome_gen = Some(WorldBiomeGenerator::new(seed));
            ctx.tile_cache.clear();
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Samples the vanilla biome name (e.g. `"cherry_grove"`) at `(dimension, block_x, block_z)`.
/// Returns null if no world seed is configured or dimension is invalid.
/// Pair every non-null result with [`rm3d_bytes_free`].
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_sample_biome_name(
    ctx: *const Rm3dContext,
    dimension: i32,
    block_x: i32,
    block_z: i32,
) -> *mut Rm3dBytes {
    guard(ptr::null_mut(), || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return ptr::null_mut();
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return ptr::null_mut();
        };
        let Some(biome_gen) = ctx.biome_gen.as_ref() else {
            return ptr::null_mut();
        };
        let sample = biome_gen.sample_block(dimension, block_x, block_z);
        alloc_bytes(biome_name(sample.biome_id).to_owned())
    })
}

/// Renders the infinite tiled 2D atlas (`[-30_000_000, +30_000_000]`) directly into `out_rgba`
/// (`width * height * 4` bytes, `RGBA8`, guaranteed `alpha = 255`), optionally overlaying
/// explored real chunks from `world_cache`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
/// `out_rgba` must be valid for writing `out_len` bytes.
#[unsafe(no_mangle)]
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub unsafe extern "C" fn rm3d_render_2d_map(
    ctx: *mut Rm3dContext,
    dimension: i32,
    center_x: f64,
    center_z: f64,
    blocks_per_pixel: f32,
    width: u32,
    height: u32,
    show_real_chunks: u8,
    out_rgba: *mut u8,
    out_len: usize,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out_rgba.is_null() {
            return Rm3dStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        if !center_x.is_finite()
            || !center_z.is_finite()
            || !blocks_per_pixel.is_finite()
            || blocks_per_pixel <= 0.0
            || width == 0
            || height == 0
        {
            return Rm3dStatus::InvalidArgument;
        }
        let w = usize::try_from(width).unwrap_or(0);
        let h = usize::try_from(height).unwrap_or(0);
        let Some(expected_bytes) = w.checked_mul(h).and_then(|px| px.checked_mul(4)) else {
            return Rm3dStatus::InvalidArgument;
        };
        if out_len < expected_bytes || isize::try_from(expected_bytes).is_err() {
            return Rm3dStatus::InvalidArgument;
        }

        let bpp = f64::from(blocks_per_pixel);
        let half_w = f64::from(width) * 0.5;
        let half_h = f64::from(height) * 0.5;

        let zoom_level = select_zoom_level(blocks_per_pixel);
        let step = 1i64 << zoom_level;
        let tile_span = (TILE_SIZE as i64) * step;

        // 1. Ensure visible biome tiles are generated in parallel via rayon.
        if let Some(biome_gen) = ctx.biome_gen.as_ref() {
            let min_wx = (center_x - half_w * bpp)
                .floor()
                .clamp(-30_000_000.0, 30_000_000.0) as i64;
            let max_wx = (center_x + half_w * bpp)
                .ceil()
                .clamp(-30_000_000.0, 30_000_000.0) as i64;
            let min_wz = (center_z - half_h * bpp)
                .floor()
                .clamp(-30_000_000.0, 30_000_000.0) as i64;
            let max_wz = (center_z + half_h * bpp)
                .ceil()
                .clamp(-30_000_000.0, 30_000_000.0) as i64;

            let min_tx = min_wx.div_euclid(tile_span) as i32;
            let max_tx = max_wx.div_euclid(tile_span) as i32;
            let min_tz = min_wz.div_euclid(tile_span) as i32;
            let max_tz = max_wz.div_euclid(tile_span) as i32;

            let mut needed = Vec::new();
            for tz in min_tz..=max_tz {
                for tx in min_tx..=max_tx {
                    needed.push(TileKey {
                        dimension,
                        zoom_level,
                        tile_x: tx,
                        tile_z: tz,
                    });
                }
            }
            ctx.tile_cache
                .ensure_visible_parallel(biome_gen, &needed, MAX_NEW_TILES_PER_FRAME);
        }

        // 2. Parallel compositing of biome tiles + optional explored real-chunk overlay.
        // SAFETY: `out_rgba` is valid for writing `expected_bytes` bytes.
        let out_slice = unsafe { slice::from_raw_parts_mut(out_rgba, expected_bytes) };
        let tile_cache = &ctx.tile_cache;
        let world_cache = &ctx.world_cache;
        let overlay_real = show_real_chunks != 0 && world_cache.stats().cached_chunks > 0;
        let shade_step = (blocks_per_pixel.round() as i32).max(1);

        out_slice
            .par_chunks_mut(w * 4)
            .enumerate()
            .for_each(|(py, row)| {
                let wz_f = center_z + (py as f64 - half_h) * bpp;
                let wz_i64 = wz_f.floor() as i64;
                let out_of_z = !(-30_000_000..=30_000_000).contains(&wz_i64);
                let tz = wz_i64.div_euclid(tile_span) as i32;
                let tile_py = (wz_i64.rem_euclid(tile_span) / step) as usize;
                let wz = wz_i64.clamp(-30_000_000, 30_000_000) as i32;
                let cz = wz >> 4;
                let lz = (wz & 15) as usize;

                let nw_z = wz.saturating_sub(shade_step);
                let nw_cz = nw_z >> 4;
                let nw_lz = (nw_z & 15) as usize;

                for px in 0..w {
                    let wx_f = center_x + (px as f64 - half_w) * bpp;
                    let wx_i64 = wx_f.floor() as i64;
                    let off = px * 4;

                    if out_of_z || !(-30_000_000..=30_000_000).contains(&wx_i64) {
                        row[off..off + 4].copy_from_slice(&[10, 14, 24, 255]);
                        continue;
                    }

                    // Priority 1: explored real chunk overlay (if enabled).
                    if overlay_real {
                        let wx = wx_i64 as i32;
                        let cx = wx >> 4;
                        if let Some(surf) =
                            world_cache.peek_surface(dimension, ChunkPos::new(cx, cz))
                        {
                            let col = surf.column((wx & 15) as usize, lz);
                            if !col.is_void() {
                                let nw_x = wx.saturating_sub(shade_step);
                                let nw_y = world_cache
                                    .peek_surface(dimension, ChunkPos::new(nw_x >> 4, nw_cz))
                                    .map(|s| s.column((nw_x & 15) as usize, nw_lz))
                                    .filter(|c| !c.is_void())
                                    .map_or(col.top_y, |c| c.top_y);
                                let dh = f32::from(col.top_y - nw_y).clamp(-6.0, 6.0);
                                let shade = 1.0 + dh * 0.045;
                                let [r, g, b, _] = col.rgba.to_le_bytes();
                                row[off] = (f32::from(r) * shade).clamp(0.0, 255.0) as u8;
                                row[off + 1] = (f32::from(g) * shade).clamp(0.0, 255.0) as u8;
                                row[off + 2] = (f32::from(b) * shade).clamp(0.0, 255.0) as u8;
                                row[off + 3] = 255;
                                continue;
                            }
                        }
                    }

                    // Priority 2: pre-rendered 2D biome tile from LRU TileCache.
                    let tx = wx_i64.div_euclid(tile_span) as i32;
                    let tile_px = (wx_i64.rem_euclid(tile_span) / step) as usize;
                    let key = TileKey {
                        dimension,
                        zoom_level,
                        tile_x: tx,
                        tile_z: tz,
                    };
                    if let Some(tile) = tile_cache.peek(&key) {
                        let toff = (tile_py * TILE_SIZE + tile_px) * 4;
                        row[off..off + 4].copy_from_slice(&tile.rgba[toff..toff + 4]);
                    } else {
                        row[off..off + 4].copy_from_slice(&[14, 20, 34, 255]);
                    }
                }
            });

        Rm3dStatus::Ok
    });
    status as i32
}

/// Decodes an `RM3B` v1 binary chunk batch and stores real explored chunk surfaces in `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively. `data_ptr` must be valid for
/// `data_len` bytes when `data_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_ingest_chunks(
    ctx: *mut Rm3dContext,
    data_ptr: *const u8,
    data_len: usize,
    out_ingested: *mut u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if data_len == 0 || data_ptr.is_null() || isize::try_from(data_len).is_err() {
            return if data_ptr.is_null() {
                Rm3dStatus::NullPointer
            } else {
                Rm3dStatus::CorruptPayload
            };
        }
        // SAFETY: non-null readable slice.
        let bytes = unsafe { slice::from_raw_parts(data_ptr, data_len) };
        let Ok(chunks) = decode_chunk_batch(bytes) else {
            return Rm3dStatus::CorruptPayload;
        };
        let count = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        for chunk in chunks {
            let _ = ctx.world_cache.upsert(chunk);
        }
        if !out_ingested.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_ingested.write_unaligned(count) };
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Removes a single real chunk from `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_remove_chunk(
    ctx: *mut Rm3dContext,
    dimension: i32,
    chunk_x: i32,
    chunk_z: i32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        let _ = ctx
            .world_cache
            .remove(dimension, ChunkPos::new(chunk_x, chunk_z));
        Rm3dStatus::Ok
    });
    status as i32
}

/// Writes explored-chunk and tile-cache statistics into `out_stats`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently. `out_stats` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_cache_stats(
    ctx: *const Rm3dContext,
    out_stats: *mut Rm3dCacheStats,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out_stats.is_null() {
            return Rm3dStatus::NullPointer;
        }
        let wstats = ctx.world_cache.stats();
        let stats = Rm3dCacheStats {
            cached_chunks: u32::try_from(wstats.cached_chunks).unwrap_or(u32::MAX),
            cached_tiles: u32::try_from(ctx.tile_cache.len()).unwrap_or(u32::MAX),
            tile_hits: ctx.tile_cache.hits(),
            tile_misses: ctx.tile_cache.misses(),
            tile_evictions: ctx.tile_cache.evictions(),
            chunk_evictions: wstats.evictions,
            reserved: 0,
        };
        // SAFETY: `out_stats` is non-null and writable.
        unsafe { out_stats.write_unaligned(stats) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Drops all cached real chunks and 2D biome tiles from `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_cache_clear(ctx: *mut Rm3dContext) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        ctx.world_cache.clear();
        ctx.tile_cache.clear();
        Rm3dStatus::Ok
    });
    status as i32
}

/// Formats a diagnostic summary of the last player update into a newly allocated [`Rm3dBytes`].
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_context_describe(ctx: *const Rm3dContext) -> *mut Rm3dBytes {
    guard(ptr::null_mut(), || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return ptr::null_mut();
        };
        let Some(s) = ctx.last_summary else {
            return ptr::null_mut();
        };
        let mut text = String::with_capacity(128);
        let _ = write!(
            text,
            "[{}] block ({}, {}, {}) chunk ({}, {}) region ({}, {}) section {} facing {} yaw {:.1} pitch {:.1} updates {} cached_chunks {}",
            s.dimension.key(),
            s.block.x,
            s.block.y,
            s.block.z,
            s.chunk.x,
            s.chunk.z,
            s.region.x,
            s.region.z,
            s.section_y,
            s.facing.name(),
            s.yaw,
            s.pitch,
            ctx.update_count,
            ctx.world_cache.stats().cached_chunks,
        );
        alloc_bytes(text)
    })
}

/// Returns the data pointer of `bytes`, or null if `bytes` is null.
///
/// # Safety
///
/// `bytes` must be null or a live pointer from an `Rm3dBytes`-returning function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_ptr(bytes: *const Rm3dBytes) -> *const u8 {
    guard(ptr::null(), || {
        // SAFETY: shared bytes pointer per contract.
        let Some(b) = (unsafe { bytes.as_ref() }) else {
            return ptr::null();
        };
        b.data.as_ptr()
    })
}

/// Returns the byte length of `bytes`, or `0` if `bytes` is null.
///
/// # Safety
///
/// `bytes` must be null or a live pointer from an `Rm3dBytes`-returning function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_len(bytes: *const Rm3dBytes) -> usize {
    guard(0, || {
        // SAFETY: shared bytes pointer per contract.
        let Some(b) = (unsafe { bytes.as_ref() }) else {
            return 0;
        };
        b.data.len()
    })
}

/// Releases an [`Rm3dBytes`] buffer. Passing null is a safe no-op.
///
/// # Safety
///
/// `bytes` must be null or a live pointer not previously freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_free(bytes: *mut Rm3dBytes) {
    if bytes.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: allocated by `Box::into_raw` in `alloc_bytes`.
        let _owned = unsafe { Box::from_raw(bytes) };
        LIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, size_of};

    #[test]
    fn abi_version_and_struct_layouts_are_pinned() {
        assert_eq!(rm3d_abi_version(), 5);
        assert_eq!(size_of::<Rm3dPlayerInfo>(), 56);
        assert_eq!(align_of::<Rm3dPlayerInfo>(), 4);
        assert_eq!(size_of::<Rm3dCacheStats>(), 48);
        assert_eq!(align_of::<Rm3dCacheStats>(), 8);
    }

    #[test]
    fn tiled_2d_render_and_biome_sampling_work_across_world_bounds() {
        let ctx = rm3d_context_new();
        assert!(!ctx.is_null());

        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_set_world_seed(ctx, 1, 123_456_789) }, 0);

        // Sample biome near Far Lands (29_000_000, -29_000_000) without panic or OOM!
        // SAFETY: live ctx.
        let name_ptr = unsafe { rm3d_sample_biome_name(ctx, 0, 29_000_000, -29_000_000) };
        assert!(!name_ptr.is_null());
        // SAFETY: live bytes ptr.
        let len = unsafe { rm3d_bytes_len(name_ptr) };
        assert!(len > 0);
        // SAFETY: live bytes ptr.
        unsafe { rm3d_bytes_free(name_ptr) };

        // Render 64x64 viewport at zoom 8.0 b/px near (0, 0).
        let mut rgba = vec![0u8; 64 * 64 * 4];
        // SAFETY: live ctx and valid output slice.
        let rc = unsafe {
            rm3d_render_2d_map(
                ctx,
                0,
                0.0,
                0.0,
                8.0,
                64,
                64,
                1,
                rgba.as_mut_ptr(),
                rgba.len(),
            )
        };
        assert_eq!(rc, 0);
        assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));

        let mut stats = Rm3dCacheStats::default();
        // SAFETY: live ctx and writable stats.
        assert_eq!(unsafe { rm3d_cache_stats(ctx, &raw mut stats) }, 0);
        assert!(stats.cached_tiles >= 1);

        // SAFETY: live ctx.
        unsafe { rm3d_context_free(ctx) };
    }
}
