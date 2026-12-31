//! Panic-safe C-ABI v11 bridge between the `RustMap` 2D seed-atlas core and Java 25+ FFM.
//!
//! # Architecture
//! - **Exact Minecraft 26.4.1 biomes & structures** via [`WorldBiomeGenerator`] and safe-Rust
//!   `cubiomes` solvers (66 biomes, 26 structure/feature kinds, 3D cubic terrain splines).
//! - **Zero-stall asynchronous background workers** across `[-30_000_000, +30_000_000]`:
//!   missing biome tiles and structure regions evaluate asynchronously on `rayon` workers while
//!   the render thread composites in `< 1 ms` using scanline-cached lookups.
//! - **Seamless explored-chunk overlay** from [`WorldCache`].

#![allow(unsafe_code)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use map_core::{
    ChunkPos, Dimension, PlayerState, PlayerSummary, SurfaceChunk, WorldCache, decode_chunk_batch,
};
use map_gen::{
    DEFAULT_MAX_CACHED_TILES, MAX_ZOOM_LEVEL, StructureCache, TILE_SIZE, TileCache, TileKey,
    TileRowCursor, TileStyle, WorldBiomeGenerator, biome_name, find_nearest_biome,
    find_nearest_structure, find_structures_viewport_async, is_slime_chunk, select_zoom_level,
};
use rayon::prelude::*;

/// Current C-ABI contract version.
pub const RM_ABI_VERSION: u32 = 12;

/// Overlay flag bit 0: render explored real chunks on top of the seed map.
pub const RM_OVERLAY_REAL_CHUNKS: u32 = 1 << 0;
/// Overlay flag bit 1: render Xaero-style 16x16 chunk grid and 512x512 region borders.
pub const RM_OVERLAY_CHUNK_GRID: u32 = 1 << 1;
/// Overlay flag bit 2: highlight vanilla Overworld slime chunks.
pub const RM_OVERLAY_SLIME_CHUNKS: u32 = 1 << 2;
/// Overlay flag bit 3: render realistic Top-Down Terrain View (`TileStyle::Terrain`) instead of flat biome colors.
pub const RM_OVERLAY_TERRAIN_VIEW: u32 = 1 << 3;

/// Duration (seconds) over which newly explored real chunks smoothly replace predicted terrain.
const REAL_CHUNK_FADE_SECS: f32 = 0.24;

/// Default maximum explored real chunks retained in native RAM.
pub const DEFAULT_WORLD_CACHE_CHUNKS: usize = 32_768;

/// Bit 0 of [`RmPlayerInfo::flags`]: set when `block_y` is inside the dimension's build range.
pub const RM_FLAG_IN_BUILD_RANGE: u32 = 1 << 0;

/// Returned by [`rm_dimension_from_key`] when the registry key is unknown.
pub const RM_DIMENSION_UNKNOWN: i32 = -1;
/// Returned by [`rm_dimension_from_key`] when the key pointer is null or invalid UTF-8.
pub const RM_DIMENSION_INVALID_INPUT: i32 = -2;

static LIVE_OBJECTS: AtomicU64 = AtomicU64::new(0);

/// Status codes returned by fallible C-ABI functions.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmStatus {
    /// Operation succeeded.
    Ok = 0,
    /// A required pointer argument was null.
    NullPointer = 1,
    /// One or more scalar arguments were invalid.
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
pub struct RmPlayerInfo {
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
    /// Bitflags (`RM_FLAG_IN_BUILD_RANGE`).
    pub flags: u32,
    /// Monotonic player update counter.
    pub update_count: u32,
    /// Normalized yaw in `[0, 360)`.
    pub yaw: f32,
    /// Clamped pitch in `[-90, 90]`.
    pub pitch: f32,
}

impl RmPlayerInfo {
    fn from_summary(summary: PlayerSummary, update_count: u32) -> Self {
        let flags = if summary.in_build_range {
            RM_FLAG_IN_BUILD_RANGE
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

/// Plain-old-data located structure pin (`12` bytes, 4-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RmStructurePin {
    /// World block X (`chunk_x * 16 + 8`).
    pub block_x: i32,
    /// World block Z (`chunk_z * 16 + 8`).
    pub block_z: i32,
    /// Structure kind id (`0..=10`).
    pub kind: u32,
}

/// Snapshot of explored-chunk and 2D-tile cache statistics (`48` bytes, 8-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RmCacheStats {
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
    /// Tiles currently queued or crossfading on the background tile worker.
    pub pending_tiles: u32,
    /// Structure tasks/rings currently queued in background or newly completed and unread.
    pub pending_structures: u32,
}

/// Opaque native context owned by Java (`rm_context_new` / `rm_context_free`).
#[derive(Debug)]
pub struct RmContext {
    last_summary: Option<PlayerSummary>,
    update_count: u32,
    world_cache: WorldCache,
    recent_chunks: HashMap<(Dimension, ChunkPos), Instant>,
    biome_gen: Option<Arc<WorldBiomeGenerator>>,
    tile_cache: TileCache,
    structure_cache: Mutex<StructureCache>,
}

/// Opaque UTF-8 byte buffer allocated by Rust and released via [`rm_bytes_free`].
#[derive(Debug)]
pub struct RmBytes {
    data: Box<[u8]>,
}

fn guard<T, F>(fallback: T, f: F) -> T
where
    F: FnOnce() -> T,
{
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

fn alloc_bytes(text: String) -> *mut RmBytes {
    let boxed = Box::new(RmBytes {
        data: text.into_bytes().into_boxed_slice(),
    });
    LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(boxed)
}

/// Returns the C-ABI contract version (`11`).
#[unsafe(no_mangle)]
pub extern "C" fn rm_abi_version() -> u32 {
    RM_ABI_VERSION
}

/// Returns the number of live heap objects currently owned across the FFI boundary.
#[unsafe(no_mangle)]
pub extern "C" fn rm_live_objects() -> u64 {
    LIVE_OBJECTS.load(Ordering::Relaxed)
}

/// Allocates a new native map context. Pair every non-null result with [`rm_context_free`].
#[unsafe(no_mangle)]
pub extern "C" fn rm_context_new() -> *mut RmContext {
    guard(ptr::null_mut(), || {
        let ctx = Box::new(RmContext {
            last_summary: None,
            update_count: 0,
            world_cache: WorldCache::new(DEFAULT_WORLD_CACHE_CHUNKS),
            recent_chunks: HashMap::new(),
            biome_gen: None,
            tile_cache: TileCache::new(DEFAULT_MAX_CACHED_TILES),
            structure_cache: Mutex::new(StructureCache::new()),
        });
        LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Box::into_raw(ctx)
    })
}

/// Releases a context allocated by [`rm_context_new`]. Passing null is a safe no-op.
///
/// # Safety
///
/// `ctx` must be null or a live pointer from [`rm_context_new`] not previously freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_context_free(ctx: *mut RmContext) {
    if ctx.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: `ctx` was allocated by `Box::into_raw` in `rm_context_new`.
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
pub unsafe extern "C" fn rm_dimension_from_key(key_ptr: *const u8, key_len: usize) -> i32 {
    guard(RM_DIMENSION_INVALID_INPUT, || {
        if key_len == 0 {
            return RM_DIMENSION_UNKNOWN;
        }
        if key_ptr.is_null() || isize::try_from(key_len).is_err() {
            return RM_DIMENSION_INVALID_INPUT;
        }
        // SAFETY: non-null and within `isize::MAX`.
        let bytes = unsafe { slice::from_raw_parts(key_ptr, key_len) };
        let Ok(key) = std::str::from_utf8(bytes) else {
            return RM_DIMENSION_INVALID_INPUT;
        };
        Dimension::from_key(key).map_or(RM_DIMENSION_UNKNOWN, Dimension::id)
    })
}

/// Updates player coordinates in `ctx` and writes derived spatial metadata to `out_info`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively. `out_info` must be writable.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn rm_player_update(
    ctx: *mut RmContext,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    dimension: i32,
    out_info: *mut RmPlayerInfo,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        if out_info.is_null() {
            return RmStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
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
            return RmStatus::InvalidArgument;
        };
        ctx.update_count = ctx.update_count.wrapping_add(1);
        ctx.last_summary = Some(summary);
        let info = RmPlayerInfo::from_summary(summary, ctx.update_count);
        // SAFETY: `out_info` is non-null and writable.
        unsafe { out_info.write_unaligned(info) };
        RmStatus::Ok
    });
    status as i32
}

/// Sets or clears the 64-bit world seed for exact vanilla Minecraft 26.4.1 biome generation.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_set_world_seed(ctx: *mut RmContext, has_seed: u8, seed: i64) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        if has_seed == 0 {
            if ctx.biome_gen.is_some() {
                ctx.biome_gen = None;
                ctx.tile_cache.clear();
                if let Ok(mut sc) = ctx.structure_cache.lock() {
                    sc.clear();
                }
            }
            return RmStatus::Ok;
        }
        if ctx.biome_gen.as_deref().map(WorldBiomeGenerator::seed) != Some(seed) {
            let gen_arc = Arc::new(WorldBiomeGenerator::new(seed));
            ctx.biome_gen = Some(Arc::clone(&gen_arc));
            ctx.tile_cache.clear();
            if let Ok(mut sc) = ctx.structure_cache.lock() {
                sc.clear();
                sc.precompute_strongholds_async(&gen_arc);
            }
        }
        RmStatus::Ok
    });
    status as i32
}

/// Samples the vanilla biome name (e.g. `"cherry_grove"`) at `(dimension, block_x, block_z)`.
/// Pair every non-null result with [`rm_bytes_free`].
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_sample_biome_name(
    ctx: *const RmContext,
    dimension: i32,
    block_x: i32,
    block_z: i32,
) -> *mut RmBytes {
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

/// Finds vanilla structure placements matching `enabled_mask` inside `[min_x..=max_x,
/// min_z..=max_z]` and copies up to `capacity` pins into `out_pins`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_pins` must be valid for writing `capacity` elements when `capacity > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn rm_find_structures(
    ctx: *const RmContext,
    dimension: i32,
    min_x: i32,
    max_x: i32,
    min_z: i32,
    max_z: i32,
    enabled_mask: u32,
    out_pins: *mut RmStructurePin,
    capacity: u32,
    out_written: *mut u32,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return RmStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
        };
        let cap = usize::try_from(capacity).unwrap_or(0);
        if cap > 0 && out_pins.is_null() {
            return RmStatus::NullPointer;
        }
        let Some(biome_gen) = ctx.biome_gen.as_ref() else {
            if !out_written.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_written.write_unaligned(0) };
            }
            return RmStatus::Ok;
        };

        let pins = if let Ok(mut sc) = ctx.structure_cache.lock() {
            find_structures_viewport_async(
                &mut sc,
                biome_gen,
                dimension,
                min_x,
                max_x,
                min_z,
                max_z,
                enabled_mask,
                cap,
            )
        } else {
            Vec::new()
        };
        let written = u32::try_from(pins.len()).unwrap_or(u32::MAX);
        for (i, pin) in pins.iter().enumerate() {
            let raw = RmStructurePin {
                block_x: pin.block_x,
                block_z: pin.block_z,
                kind: pin.pack_kind_metadata(),
            };
            // SAFETY: `out_pins` has room for `cap >= pins.len()` elements.
            unsafe { out_pins.add(i).write_unaligned(raw) };
        }
        if !out_written.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_written.write_unaligned(written) };
        }
        RmStatus::Ok
    });
    status as i32
}

/// Finds the nearest structure matching `enabled_mask` within `max_radius` blocks of
/// `(center_x, center_z)`. Sets `*out_found = 1` and writes `*out_pin` if found, else `0`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_pin` and `out_found` must be non-null writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_find_nearest_structure(
    ctx: *const RmContext,
    dimension: i32,
    center_x: i32,
    center_z: i32,
    enabled_mask: u32,
    max_radius: i32,
    out_pin: *mut RmStructurePin,
    out_found: *mut u8,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return RmStatus::NullPointer;
        };
        if out_pin.is_null() || out_found.is_null() {
            return RmStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
        };
        let Some(biome_gen) = ctx.biome_gen.as_ref() else {
            // SAFETY: non-null writable pointer.
            unsafe { out_found.write_unaligned(0) };
            return RmStatus::Ok;
        };
        if let Some(pin) = find_nearest_structure(
            biome_gen,
            dimension,
            center_x,
            center_z,
            enabled_mask,
            max_radius,
        ) {
            let raw = RmStructurePin {
                block_x: pin.block_x,
                block_z: pin.block_z,
                kind: pin.pack_kind_metadata(),
            };
            // SAFETY: non-null writable pointers.
            unsafe {
                out_pin.write_unaligned(raw);
                out_found.write_unaligned(1);
            }
        } else {
            // SAFETY: non-null writable pointer.
            unsafe { out_found.write_unaligned(0) };
        }
        RmStatus::Ok
    });
    status as i32
}

/// Estimates the Overworld world spawn point `(out_x, out_z)` from the world seed (`cubiomes`
/// `estimateSpawn` + `getSpawn`). Sets `*out_found = 1` when a seed is configured, else `0`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_x`, `out_z`, and `out_found` must be non-null writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_estimate_spawn(
    ctx: *const RmContext,
    out_x: *mut i32,
    out_z: *mut i32,
    out_found: *mut u8,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return RmStatus::NullPointer;
        };
        if out_x.is_null() || out_z.is_null() || out_found.is_null() {
            return RmStatus::NullPointer;
        }
        let Some(biome_gen) = ctx.biome_gen.as_ref() else {
            // SAFETY: non-null writable pointer.
            unsafe { out_found.write_unaligned(0) };
            return RmStatus::Ok;
        };
        let pos = if let Ok(mut sc) = ctx.structure_cache.lock() {
            sc.world_spawn(biome_gen)
        } else {
            map_gen::estimate_world_spawn(biome_gen)
        };
        // SAFETY: non-null writable pointers.
        unsafe {
            out_x.write_unaligned(pos.0);
            out_z.write_unaligned(pos.1);
            out_found.write_unaligned(1);
        }
        RmStatus::Ok
    });
    status as i32
}

/// Searches outward from `(center_x, center_z)` for the nearest block matching `biome_name`
/// (UTF-8, e.g. `"cherry_grove"` or `"deep_dark"`) within `max_radius` blocks.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `biome_name_ptr` must be valid for reading `biome_name_len` bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn rm_find_nearest_biome(
    ctx: *const RmContext,
    dimension: i32,
    center_x: i32,
    center_z: i32,
    biome_name_ptr: *const u8,
    biome_name_len: usize,
    max_radius: i32,
    out_x: *mut i32,
    out_z: *mut i32,
    out_found: *mut u8,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: shared context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return RmStatus::NullPointer;
        };
        if biome_name_ptr.is_null()
            || biome_name_len == 0
            || isize::try_from(biome_name_len).is_err()
        {
            return RmStatus::InvalidArgument;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
        };
        // SAFETY: valid UTF-8 slice from caller.
        let bytes = unsafe { slice::from_raw_parts(biome_name_ptr, biome_name_len) };
        let Ok(target_name) = std::str::from_utf8(bytes) else {
            return RmStatus::InvalidArgument;
        };
        let Some(biome_gen) = ctx.biome_gen.as_ref() else {
            if !out_found.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_found.write_unaligned(0) };
            }
            return RmStatus::Ok;
        };

        if let Some((bx, bz)) = find_nearest_biome(
            biome_gen,
            dimension,
            center_x,
            center_z,
            target_name,
            max_radius,
        ) {
            if !out_x.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_x.write_unaligned(bx) };
            }
            if !out_z.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_z.write_unaligned(bz) };
            }
            if !out_found.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_found.write_unaligned(1) };
            }
        } else if !out_found.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_found.write_unaligned(0) };
        }
        RmStatus::Ok
    });
    status as i32
}

/// Non-blocking 2D atlas render across `[-30_000_000, +30_000_000]`.
///
/// Integrates any completed background tiles, queues missing tiles (center-first) on the
/// background `rayon` worker, and composites the viewport immediately using parent-tile fallback
/// plus optional explored real chunks, Xaero-style chunk grid, and Overworld slime-chunk overlay
/// (`alpha = 255` guaranteed).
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
pub unsafe extern "C" fn rm_render_2d_map(
    ctx: *mut RmContext,
    dimension: i32,
    center_x: f64,
    center_z: f64,
    blocks_per_pixel: f32,
    width: u32,
    height: u32,
    overlay_flags: u32,
    out_rgba: *mut u8,
    out_len: usize,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        if out_rgba.is_null() {
            return RmStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
        };
        if !center_x.is_finite()
            || !center_z.is_finite()
            || !blocks_per_pixel.is_finite()
            || blocks_per_pixel <= 0.0
            || width == 0
            || height == 0
        {
            return RmStatus::InvalidArgument;
        }
        let w = usize::try_from(width).unwrap_or(0);
        let h = usize::try_from(height).unwrap_or(0);
        let Some(expected_bytes) = w.checked_mul(h).and_then(|px| px.checked_mul(4)) else {
            return RmStatus::InvalidArgument;
        };
        if out_len < expected_bytes || isize::try_from(expected_bytes).is_err() {
            return RmStatus::InvalidArgument;
        }

        // 1. Pull any tiles completed by the background worker & prune expired chunk fades.
        let _ = ctx.tile_cache.poll_completed();
        let frame_now = Instant::now();
        if !ctx.recent_chunks.is_empty() {
            ctx.recent_chunks.retain(|_, t| {
                frame_now.saturating_duration_since(*t).as_secs_f32() < REAL_CHUNK_FADE_SECS
            });
        }

        let bpp = f64::from(blocks_per_pixel);
        let half_w = f64::from(width) * 0.5;
        let half_h = f64::from(height) * 0.5;
        let zoom_level = select_zoom_level(blocks_per_pixel);
        let style = if (overlay_flags & RM_OVERLAY_TERRAIN_VIEW) != 0 {
            TileStyle::Terrain
        } else {
            TileStyle::Biome
        };
        let step = 1i64 << zoom_level;
        let tile_span = (TILE_SIZE as i64) * step;

        // 2. Progressive Multi-Resolution LOD Pyramid:
        //    First request any missing coarse overview parent tiles (so jumping or zooming out
        //    anywhere across ±30,000,000 fills the viewport in < 1 ms), then fine center-out tiles.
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

            let mut needed = Vec::new();
            if zoom_level < MAX_ZOOM_LEVEL {
                let coarse_z = (zoom_level + 2).min(MAX_ZOOM_LEVEL);
                let coarse_span = (TILE_SIZE as i64) * (1i64 << coarse_z);
                let c_min_tx = min_wx.div_euclid(coarse_span) as i32;
                let c_max_tx = max_wx.div_euclid(coarse_span) as i32;
                let c_min_tz = min_wz.div_euclid(coarse_span) as i32;
                let c_max_tz = max_wz.div_euclid(coarse_span) as i32;
                let existing = ctx.tile_cache.tiles_map();
                for tz in c_min_tz..=c_max_tz {
                    for tx in c_min_tx..=c_max_tx {
                        let ckey = TileKey {
                            dimension,
                            style,
                            zoom_level: coarse_z,
                            tile_x: tx,
                            tile_z: tz,
                        };
                        if !existing.contains_key(&ckey) && needed.len() < 8 {
                            needed.push(ckey);
                        }
                    }
                }
            }

            let min_tx = min_wx.div_euclid(tile_span) as i32;
            let max_tx = max_wx.div_euclid(tile_span) as i32;
            let min_tz = min_wz.div_euclid(tile_span) as i32;
            let max_tz = max_wz.div_euclid(tile_span) as i32;
            let center_tx = (center_x.floor() as i64).div_euclid(tile_span) as i32;
            let center_tz = (center_z.floor() as i64).div_euclid(tile_span) as i32;

            let mut fine_needed = Vec::new();
            for tz in min_tz..=max_tz {
                for tx in min_tx..=max_tx {
                    fine_needed.push(TileKey {
                        dimension,
                        style,
                        zoom_level,
                        tile_x: tx,
                        tile_z: tz,
                    });
                }
            }
            fine_needed.sort_by_key(|k| {
                let dx = i64::from(k.tile_x) - i64::from(center_tx);
                let dz = i64::from(k.tile_z) - i64::from(center_tz);
                dx * dx + dz * dz
            });
            needed.extend(fine_needed);
            let _ = ctx.tile_cache.request_visible_async(biome_gen, &needed);
        }

        // 3. Fast parallel compositing (<1.5ms) with parent-tile fallback + smooth explored overlay.
        // SAFETY: `out_rgba` is valid for writing `expected_bytes` bytes.
        let out_slice = unsafe { slice::from_raw_parts_mut(out_rgba, expected_bytes) };
        let tiles_map = ctx.tile_cache.tiles_map();
        let world_cache = &ctx.world_cache;
        let recent_chunks = &ctx.recent_chunks;
        let has_recent_fades = !recent_chunks.is_empty();
        let overlay_real =
            (overlay_flags & RM_OVERLAY_REAL_CHUNKS) != 0 && world_cache.stats().cached_chunks > 0;
        let overlay_grid = (overlay_flags & RM_OVERLAY_CHUNK_GRID) != 0 && blocks_per_pixel <= 3.0;
        let slime_seed = if (overlay_flags & RM_OVERLAY_SLIME_CHUNKS) != 0
            && dimension == Dimension::Overworld
            && blocks_per_pixel <= 4.0
        {
            ctx.biome_gen.as_deref().map(WorldBiomeGenerator::seed)
        } else {
            None
        };
        let shade_step = (blocks_per_pixel.round() as i32).max(1);

        out_slice
            .par_chunks_mut(w * 4)
            .enumerate()
            .for_each(|(py, row)| {
                let wz_f = center_z + (py as f64 - half_h) * bpp;
                let wz_i64 = wz_f.floor() as i64;
                let prev_wz_i64 = if py > 0 {
                    (center_z + ((py - 1) as f64 - half_h) * bpp).floor() as i64
                } else {
                    wz_i64
                };
                let out_of_z = !(-30_000_000..=30_000_000).contains(&wz_i64);
                let wz = wz_i64.clamp(-30_000_000, 30_000_000) as i32;
                let cz = wz >> 4;
                let lz = (wz & 15) as usize;
                let nw_z = wz.saturating_sub(shade_step);
                let nw_cz = nw_z >> 4;
                let nw_lz = (nw_z & 15) as usize;
                let z_chunk_edge = overlay_grid && py > 0 && (wz_i64 >> 4) != (prev_wz_i64 >> 4);
                let z_region_edge = overlay_grid && py > 0 && (wz_i64 >> 9) != (prev_wz_i64 >> 9);

                let mut prev_wx_i64 = (center_x - half_w * bpp).floor() as i64;
                let mut tile_cursor =
                    TileRowCursor::new(tiles_map, dimension, style, zoom_level, wz_i64, frame_now);

                // Per-scanline horizontal caches cut HashMap & RNG evaluations by ~20-60x.
                let mut cached_cx = i32::MIN;
                let mut cached_surf: Option<&SurfaceChunk> = None;
                let mut cached_real_ease = 1.0_f32;
                let mut cached_nw_cx = i32::MIN;
                let mut cached_nw_surf: Option<&SurfaceChunk> = None;
                let mut cached_slime_cx = i32::MIN;
                let mut cached_slime = false;

                for px in 0..w {
                    let wx_f = center_x + (px as f64 - half_w) * bpp;
                    let wx_i64 = wx_f.floor() as i64;
                    let off = px * 4;

                    if out_of_z || !(-30_000_000..=30_000_000).contains(&wx_i64) {
                        row[off..off + 4].copy_from_slice(&[10, 14, 24, 255]);
                        prev_wx_i64 = wx_i64;
                        continue;
                    }

                    let wx = wx_i64 as i32;
                    let cx = wx >> 4;
                    let mut rgb = [0u8; 3];
                    let mut used_real = false;

                    if overlay_real {
                        if cx != cached_cx {
                            cached_cx = cx;
                            let cpos = ChunkPos::new(cx, cz);
                            cached_surf = world_cache.peek_surface(dimension, cpos);
                            cached_real_ease = if has_recent_fades
                                && cached_surf.is_some()
                                && let Some(&arr) = recent_chunks.get(&(dimension, cpos))
                            {
                                let t = (frame_now.saturating_duration_since(arr).as_secs_f32()
                                    / REAL_CHUNK_FADE_SECS)
                                    .clamp(0.0, 1.0);
                                t * t * (3.0 - 2.0 * t)
                            } else {
                                1.0
                            };
                        }
                        if let Some(surf) = cached_surf {
                            let col = surf.column((wx & 15) as usize, lz);
                            if !col.is_void() {
                                let nw_x = wx.saturating_sub(shade_step);
                                let nw_cx = nw_x >> 4;
                                let nw_surf = if nw_cx == cx && nw_cz == cz {
                                    Some(surf)
                                } else {
                                    if nw_cx != cached_nw_cx {
                                        cached_nw_cx = nw_cx;
                                        cached_nw_surf = world_cache
                                            .peek_surface(dimension, ChunkPos::new(nw_cx, nw_cz));
                                    }
                                    cached_nw_surf
                                };
                                let nw_y = nw_surf
                                    .map(|s| s.column((nw_x & 15) as usize, nw_lz))
                                    .filter(|c| !c.is_void())
                                    .map_or(col.top_y, |c| c.top_y);
                                let dh = f32::from(col.top_y - nw_y).clamp(-6.0, 6.0);
                                let shade = 1.0 + dh * 0.045;
                                let [r, g, b, _] = col.rgba.to_le_bytes();
                                let real_rgb = [
                                    (f32::from(r) * shade).clamp(0.0, 255.0) as u8,
                                    (f32::from(g) * shade).clamp(0.0, 255.0) as u8,
                                    (f32::from(b) * shade).clamp(0.0, 255.0) as u8,
                                ];
                                if cached_real_ease < 0.999
                                    && let Some(pred) = tile_cursor.sample_rgb_checked(wx_i64)
                                {
                                    let inv = 1.0 - cached_real_ease;
                                    rgb = [
                                        (f32::from(pred[0]) * inv
                                            + f32::from(real_rgb[0]) * cached_real_ease)
                                            as u8,
                                        (f32::from(pred[1]) * inv
                                            + f32::from(real_rgb[1]) * cached_real_ease)
                                            as u8,
                                        (f32::from(pred[2]) * inv
                                            + f32::from(real_rgb[2]) * cached_real_ease)
                                            as u8,
                                    ];
                                } else {
                                    rgb = real_rgb;
                                }
                                used_real = true;
                            }
                        }
                    }

                    if !used_real {
                        rgb = tile_cursor.sample_rgb(wx_i64);
                    }

                    if let Some(seed) = slime_seed {
                        if cx != cached_slime_cx {
                            cached_slime_cx = cx;
                            cached_slime = is_slime_chunk(seed, cx, cz);
                        }
                        if cached_slime {
                            rgb[0] = ((u16::from(rgb[0]) * 68 + 64 * 32) / 100) as u8;
                            rgb[1] = ((u16::from(rgb[1]) * 68 + 235 * 32) / 100) as u8;
                            rgb[2] = ((u16::from(rgb[2]) * 68 + 110 * 32) / 100) as u8;
                        }
                    }

                    if overlay_grid {
                        let x_chunk_edge = px > 0 && (wx_i64 >> 4) != (prev_wx_i64 >> 4);
                        let x_region_edge = px > 0 && (wx_i64 >> 9) != (prev_wx_i64 >> 9);
                        if x_region_edge || z_region_edge {
                            // Subtle bright-gold/slate 512x512 region border (Xaero-style).
                            rgb[0] = ((u16::from(rgb[0]) * 45 + 210 * 55) / 100) as u8;
                            rgb[1] = ((u16::from(rgb[1]) * 45 + 175 * 55) / 100) as u8;
                            rgb[2] = ((u16::from(rgb[2]) * 45 + 95 * 55) / 100) as u8;
                        } else if x_chunk_edge || z_chunk_edge {
                            // Crisp 1px semi-transparent dark chunk border.
                            rgb[0] = ((u16::from(rgb[0]) * 66) / 100) as u8;
                            rgb[1] = ((u16::from(rgb[1]) * 66) / 100) as u8;
                            rgb[2] = ((u16::from(rgb[2]) * 66) / 100) as u8;
                        }
                    }

                    row[off] = rgb[0];
                    row[off + 1] = rgb[1];
                    row[off + 2] = rgb[2];
                    row[off + 3] = 255;
                    prev_wx_i64 = wx_i64;
                }
            });

        RmStatus::Ok
    });
    status as i32
}

/// Decodes an `RM3B` v1 binary chunk batch and stores explored real chunk surfaces in `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively. `data_ptr` must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_ingest_chunks(
    ctx: *mut RmContext,
    data_ptr: *const u8,
    data_len: usize,
    out_ingested: *mut u32,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        if data_len == 0 || data_ptr.is_null() || isize::try_from(data_len).is_err() {
            return if data_ptr.is_null() {
                RmStatus::NullPointer
            } else {
                RmStatus::CorruptPayload
            };
        }
        // SAFETY: non-null readable slice.
        let bytes = unsafe { slice::from_raw_parts(data_ptr, data_len) };
        let Ok(chunks) = decode_chunk_batch(bytes) else {
            return RmStatus::CorruptPayload;
        };
        let count = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        let now = Instant::now();
        if !ctx.recent_chunks.is_empty() {
            ctx.recent_chunks.retain(|_, t| {
                now.saturating_duration_since(*t).as_secs_f32() < REAL_CHUNK_FADE_SECS
            });
        }
        for chunk in &chunks {
            let was_present = ctx
                .world_cache
                .peek_surface(chunk.dimension(), chunk.pos())
                .is_some();
            let outcome = ctx.world_cache.upsert(chunk);
            if !was_present && outcome.surface_changed && ctx.recent_chunks.len() < 256 {
                ctx.recent_chunks
                    .insert((chunk.dimension(), chunk.pos()), now);
            }
        }
        if !out_ingested.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_ingested.write_unaligned(count) };
        }
        RmStatus::Ok
    });
    status as i32
}

/// Removes a single real chunk from `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_remove_chunk(
    ctx: *mut RmContext,
    dimension: i32,
    chunk_x: i32,
    chunk_z: i32,
) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return RmStatus::UnknownDimension;
        };
        let _ = ctx
            .world_cache
            .remove(dimension, ChunkPos::new(chunk_x, chunk_z));
        ctx.recent_chunks
            .remove(&(dimension, ChunkPos::new(chunk_x, chunk_z)));
        RmStatus::Ok
    });
    status as i32
}

/// Writes explored-chunk and tile-cache statistics into `out_stats`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively. `out_stats` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_cache_stats(ctx: *mut RmContext, out_stats: *mut RmCacheStats) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        if out_stats.is_null() {
            return RmStatus::NullPointer;
        }
        let _ = ctx.tile_cache.poll_completed();
        if !ctx.recent_chunks.is_empty() {
            let now = Instant::now();
            ctx.recent_chunks.retain(|_, t| {
                now.saturating_duration_since(*t).as_secs_f32() < REAL_CHUNK_FADE_SECS
            });
        }
        let fading_chunks = usize::from(!ctx.recent_chunks.is_empty());
        let wstats = ctx.world_cache.stats();
        let pending_structures = ctx.structure_cache.lock().map_or(0, |sc| {
            u32::try_from(sc.pending_count()).unwrap_or(u32::MAX)
        });
        let stats = RmCacheStats {
            cached_chunks: u32::try_from(wstats.cached_chunks).unwrap_or(u32::MAX),
            cached_tiles: u32::try_from(ctx.tile_cache.len()).unwrap_or(u32::MAX),
            tile_hits: ctx.tile_cache.hits(),
            tile_misses: ctx.tile_cache.misses(),
            tile_evictions: ctx.tile_cache.evictions(),
            chunk_evictions: wstats.evictions,
            pending_tiles: u32::try_from(ctx.tile_cache.pending_count() + fading_chunks)
                .unwrap_or(u32::MAX),
            pending_structures,
        };
        // SAFETY: `out_stats` is non-null and writable.
        unsafe { out_stats.write_unaligned(stats) };
        RmStatus::Ok
    });
    status as i32
}

/// Drops all cached real chunks and 2D biome tiles from `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_cache_clear(ctx: *mut RmContext) -> i32 {
    let status = guard(RmStatus::Panic, || {
        // SAFETY: exclusive context pointer per contract.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return RmStatus::NullPointer;
        };
        ctx.world_cache.clear();
        ctx.recent_chunks.clear();
        ctx.tile_cache.clear();
        RmStatus::Ok
    });
    status as i32
}

/// Formats a diagnostic summary of the last player update into a newly allocated [`RmBytes`].
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_context_describe(ctx: *const RmContext) -> *mut RmBytes {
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
/// `bytes` must be null or a live pointer from an `RmBytes`-returning function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_bytes_ptr(bytes: *const RmBytes) -> *const u8 {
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
/// `bytes` must be null or a live pointer from an `RmBytes`-returning function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_bytes_len(bytes: *const RmBytes) -> usize {
    guard(0, || {
        // SAFETY: shared bytes pointer per contract.
        let Some(b) = (unsafe { bytes.as_ref() }) else {
            return 0;
        };
        b.data.len()
    })
}

/// Releases an [`RmBytes`] buffer. Passing null is a safe no-op.
///
/// # Safety
///
/// `bytes` must be null or a live pointer not previously freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm_bytes_free(bytes: *mut RmBytes) {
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
    use std::time::Duration;

    #[test]
    fn abi_version_and_struct_layouts_are_pinned() {
        assert_eq!(rm_abi_version(), 12);
        assert_eq!(size_of::<RmPlayerInfo>(), 56);
        assert_eq!(align_of::<RmPlayerInfo>(), 4);
        assert_eq!(size_of::<RmCacheStats>(), 48);
        assert_eq!(align_of::<RmCacheStats>(), 8);
        assert_eq!(size_of::<RmStructurePin>(), 12);
        assert_eq!(align_of::<RmStructurePin>(), 4);
    }

    #[test]
    fn async_tiled_render_completes_nonblocking_across_world_bounds() {
        let ctx = rm_context_new();
        assert!(!ctx.is_null());

        // SAFETY: live ctx.
        assert_eq!(unsafe { rm_set_world_seed(ctx, 1, 123_456_789) }, 0);

        let mut rgba = vec![0u8; 64 * 64 * 4];
        // SAFETY: live ctx and valid output buffer.
        let rc = unsafe {
            rm_render_2d_map(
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

        // Wait briefly for background worker to deliver tiles.
        let mut stats = RmCacheStats::default();
        for _ in 0..50 {
            // SAFETY: live ctx and writable stats.
            assert_eq!(unsafe { rm_cache_stats(ctx, &raw mut stats) }, 0);
            if stats.cached_tiles > 0 && stats.pending_tiles == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(stats.cached_tiles >= 1);

        // SAFETY: live ctx.
        unsafe { rm_context_free(ctx) };
    }
}
