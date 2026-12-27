//! C-ABI bridge between the RustMap3D core and the Java 25+ Foreign Function & Memory API.
//!
//! # Contract
//!
//! * Every exported function is `extern "C"`, never unwinds (panics are caught and turned
//!   into [`Rm3dStatus::Panic`] / null results) and validates all pointers for null.
//! * **Ownership:** every object returned to Java has exactly one paired release function:
//!   - [`rm3d_context_new`] / [`rm3d_context_new_with_capacity`] ↔ [`rm3d_context_free`]
//!   - [`rm3d_context_describe`] ↔ [`rm3d_bytes_free`]
//!   - [`rm3d_build_chunk_mesh`] / [`rm3d_build_player_marker`] ↔ [`rm3d_mesh_free`]
//!
//!   Passing null to any release function is a no-op. [`rm3d_live_objects`] reports the number
//!   of handles not yet released, so leak tests can run on both sides of the boundary.
//! * Memory passed *in* by Java is only borrowed for the duration of the call and never retained.
//! * An [`Rm3dContext`] is not thread-safe: the caller must serialise calls per context.

#![allow(unsafe_code)] // This crate *is* the unsafe boundary; every block is documented.

use core::{ptr, slice, str};
use std::collections::{BTreeMap, HashMap};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use map_core::{
    ChunkPos, Dimension, NeighborSurfaces, PlayerState, PlayerSummary, SurfaceChunk, WireError,
    WorldCache, decode_chunk_batch,
};
use map_gen::{WorldSeed, generate_chunks_parallel};
use map_mesh::{LodLevel, MeshBuffer, MeshOptions, build_player_marker, build_surface_mesh};
use rayon::prelude::*;

/// Version of this ABI. Bumped on every incompatible change; checked by Java at load time.
pub const ABI_VERSION: u32 = 4;

/// Default maximum number of real explored chunks kept in a context's [`WorldCache`].
pub const DEFAULT_MAX_CACHED_CHUNKS: usize = 4096;
/// Default speculative generation radius in chunks around the player/camera.
pub const DEFAULT_SPECULATIVE_RADIUS: u32 = 64;
/// Maximum allowed speculative radius in chunks (`160` = `321×321` chunk window).
pub const MAX_SPECULATIVE_RADIUS: u32 = 160;
/// Maximum speculative surface chunks kept in RAM before evicting farthest/oldest entries.
pub const MAX_SPECULATIVE_CACHE_CHUNKS: usize = 40_000;

/// Returned by [`rm3d_dimension_from_key`] for a well-formed but unknown key.
pub const DIMENSION_UNKNOWN: i32 = -1;
/// Returned by [`rm3d_dimension_from_key`] for null / oversized / non-UTF-8 input.
pub const DIMENSION_INVALID_INPUT: i32 = -2;

/// [`Rm3dPlayerInfo::flags`] bit: the player is inside the dimension's build height.
pub const FLAG_IN_BUILD_RANGE: u32 = 0x0000_0001;

/// Status codes returned by fallible functions.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rm3dStatus {
    /// Success.
    Ok = 0,
    /// A required pointer argument was null.
    NullPointer = 1,
    /// An argument was out of range or not finite.
    InvalidArgument = 2,
    /// The dimension id is not known.
    UnknownDimension = 3,
    /// An internal panic was caught; the call had no effect.
    Panic = 4,
    /// A binary chunk batch packet failed wire validation.
    CorruptPayload = 5,
}

/// Player information written by [`rm3d_player_update`]. 56 bytes, 4-byte aligned, no padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rm3dPlayerInfo {
    /// Block X of the feet.
    pub block_x: i32,
    /// Block Y of the feet.
    pub block_y: i32,
    /// Block Z of the feet.
    pub block_z: i32,
    /// Chunk X.
    pub chunk_x: i32,
    /// Chunk Z.
    pub chunk_z: i32,
    /// Region X.
    pub region_x: i32,
    /// Region Z.
    pub region_z: i32,
    /// Chunk section index of the feet.
    pub section_y: i32,
    /// Facing id (0 south, 1 west, 2 north, 3 east).
    pub facing: i32,
    /// Dimension id (0 overworld, 1 nether, 2 end).
    pub dimension: i32,
    /// Bit set of `FLAG_*` constants.
    pub flags: u32,
    /// Number of successful updates on this context (wrapping).
    pub update_count: u32,
    /// Yaw normalised to `[0, 360)`.
    pub yaw: f32,
    /// Pitch clamped to `[-90, 90]`.
    pub pitch: f32,
}

const _: () = assert!(size_of::<Rm3dPlayerInfo>() == 56);
const _: () = assert!(align_of::<Rm3dPlayerInfo>() == 4);

impl Rm3dPlayerInfo {
    fn from_summary(s: &PlayerSummary, update_count: u32) -> Self {
        Self {
            block_x: s.block.x,
            block_y: s.block.y,
            block_z: s.block.z,
            chunk_x: s.chunk.x,
            chunk_z: s.chunk.z,
            region_x: s.region.x,
            region_z: s.region.z,
            section_y: s.section_y,
            facing: s.facing.id(),
            dimension: s.dimension.id(),
            flags: if s.in_build_range {
                FLAG_IN_BUILD_RANGE
            } else {
                0
            },
            update_count,
            yaw: s.yaw,
            pitch: s.pitch,
        }
    }
}

/// Chunk & mesh cache counters written by [`rm3d_cache_stats`]. 56 bytes, 8-byte aligned.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rm3dCacheStats {
    /// Successful chunk surface lookups.
    pub chunk_hits: u64,
    /// Failed chunk surface lookups.
    pub chunk_misses: u64,
    /// Total chunks evicted by the LRU cap.
    pub chunk_evictions: u64,
    /// Mesh requests served directly from the cached mesh table.
    pub mesh_hits: u64,
    /// Mesh requests that required running the 3D surface mesher.
    pub mesh_misses: u64,
    /// Real explored chunks currently stored in the cache.
    pub cached_chunks: u32,
    /// Chunks currently marked dirty (pending mesh rebuild).
    pub dirty_chunks: u32,
    /// Built `(dimension, chunk, lod)` meshes currently cached.
    pub cached_meshes: u32,
    /// Speculative seed-generated chunks currently cached.
    pub speculative_chunks: u32,
}

const _: () = assert!(size_of::<Rm3dCacheStats>() == 56);
const _: () = assert!(align_of::<Rm3dCacheStats>() == 8);

/// Per-chunk residency and mesh-invalidation metadata written by [`rm3d_copy_resident_chunks`].
/// 16 bytes, 8-byte aligned, zero padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rm3dChunkMeta {
    /// Monotonic epoch bumped whenever this chunk's surface or any cardinal neighbour changes.
    pub mesh_epoch: u64,
    /// Chunk X coordinate.
    pub chunk_x: i32,
    /// Chunk Z coordinate.
    pub chunk_z: i32,
}

const _: () = assert!(size_of::<Rm3dChunkMeta>() == 16);
const _: () = assert!(align_of::<Rm3dChunkMeta>() == 8);

#[derive(Debug, Clone)]
struct SharedMeshData {
    vertex_bytes: Arc<[u8]>,
    vertex_count: u32,
    index_bytes: Arc<[u8]>,
    index_count: u32,
}

impl SharedMeshData {
    fn from_buffer(buf: &MeshBuffer) -> Self {
        let index_count = u32::try_from(buf.index_count()).unwrap_or(0);
        Self {
            vertex_bytes: Arc::from(buf.vertex_bytes()),
            vertex_count: buf.vertex_count(),
            index_bytes: Arc::from(buf.index_bytes()),
            index_count,
        }
    }
}

#[derive(Debug)]
struct SpecEntry {
    surface: SurfaceChunk,
    mesh_epoch: u64,
}

type MeshCacheKey = (Dimension, ChunkPos, LodLevel);

/// Opaque per-session state owned by Java through a raw pointer.
#[derive(Debug)]
pub struct Rm3dContext {
    last: Option<PlayerSummary>,
    updates: u32,
    world_cache: WorldCache,
    world_seed: Option<WorldSeed>,
    spec_radius: u32,
    spec_epoch_counter: u64,
    spec_cache: HashMap<(Dimension, ChunkPos), SpecEntry>,
    mesh_cache: BTreeMap<MeshCacheKey, SharedMeshData>,
    mesh_hits: u64,
    mesh_misses: u64,
    scratch_mesh: MeshBuffer,
}

impl Default for Rm3dContext {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_MAX_CACHED_CHUNKS)
    }
}

impl Rm3dContext {
    fn with_capacity(max_chunks: usize) -> Self {
        Self {
            last: None,
            updates: 0,
            world_cache: WorldCache::new(max_chunks),
            world_seed: None,
            spec_radius: DEFAULT_SPECULATIVE_RADIUS,
            spec_epoch_counter: 1u64 << 48,
            spec_cache: HashMap::new(),
            mesh_cache: BTreeMap::new(),
            mesh_hits: 0,
            mesh_misses: 0,
            scratch_mesh: MeshBuffer::new(),
        }
    }

    fn next_spec_epoch(&mut self) -> u64 {
        self.spec_epoch_counter += 1;
        self.spec_epoch_counter
    }

    fn drop_meshes_for(&mut self, dimension: Dimension, pos: ChunkPos) {
        for lod in LodLevel::ALL {
            self.mesh_cache.remove(&(dimension, pos, lod));
        }
    }

    fn invalidate_spec_neighbors(&mut self, dimension: Dimension, pos: ChunkPos) {
        let neighbors = [
            ChunkPos::new(pos.x, pos.z - 1),
            ChunkPos::new(pos.x, pos.z + 1),
            ChunkPos::new(pos.x - 1, pos.z),
            ChunkPos::new(pos.x + 1, pos.z),
        ];
        for npos in neighbors {
            if self.spec_cache.contains_key(&(dimension, npos)) {
                let epoch = self.next_spec_epoch();
                if let Some(entry) = self.spec_cache.get_mut(&(dimension, npos)) {
                    entry.mesh_epoch = epoch;
                }
                self.drop_meshes_for(dimension, npos);
            }
        }
    }

    /// Priority lookup: real explored chunk first, speculative seed chunk second.
    fn surface_at(&self, dimension: Dimension, pos: ChunkPos) -> Option<(&SurfaceChunk, bool)> {
        if let Some(real) = self.world_cache.peek_surface(dimension, pos) {
            return Some((real, true));
        }
        self.spec_cache
            .get(&(dimension, pos))
            .map(|e| (&e.surface, false))
    }

    fn combined_neighbors(&self, dimension: Dimension, pos: ChunkPos) -> NeighborSurfaces<'_> {
        NeighborSurfaces {
            north: self
                .surface_at(dimension, ChunkPos::new(pos.x, pos.z - 1))
                .map(|(s, _)| s),
            south: self
                .surface_at(dimension, ChunkPos::new(pos.x, pos.z + 1))
                .map(|(s, _)| s),
            west: self
                .surface_at(dimension, ChunkPos::new(pos.x - 1, pos.z))
                .map(|(s, _)| s),
            east: self
                .surface_at(dimension, ChunkPos::new(pos.x + 1, pos.z))
                .map(|(s, _)| s),
        }
    }
}

/// Opaque, immutable byte buffer owned by Java until [`rm3d_bytes_free`].
#[derive(Debug)]
pub struct Rm3dBytes {
    data: Box<[u8]>,
}

/// Opaque, immutable GPU mesh buffer handle owned by Java until [`rm3d_mesh_free`].
#[derive(Debug)]
pub struct Rm3dMesh {
    data: SharedMeshData,
}

static LIVE_OBJECTS: AtomicU64 = AtomicU64::new(0);

fn track_alloc() {
    LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
}

fn track_free() {
    LIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
}

fn guard<R>(on_panic: R, f: impl FnOnce() -> R) -> R {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(on_panic)
}

fn into_bytes_handle(data: Vec<u8>) -> *mut Rm3dBytes {
    track_alloc();
    Box::into_raw(Box::new(Rm3dBytes {
        data: data.into_boxed_slice(),
    }))
}

fn into_mesh_handle(data: SharedMeshData) -> *mut Rm3dMesh {
    track_alloc();
    Box::into_raw(Box::new(Rm3dMesh { data }))
}

fn describe(s: &PlayerSummary, updates: u32, cached_chunks: usize) -> String {
    format!(
        "[{}] block ({}, {}, {}) chunk ({}, {}) region ({}, {}) section {} facing {} \
         yaw {:.1} pitch {:.1} updates {} cached_chunks {}",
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
        updates,
        cached_chunks
    )
}

/// Returns [`ABI_VERSION`].
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_abi_version() -> u32 {
    ABI_VERSION
}

/// Number of objects handed out to the caller and not yet released (diagnostics/leak tests).
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_live_objects() -> u64 {
    LIVE_OBJECTS.load(Ordering::Relaxed)
}

/// Creates a new context with [`DEFAULT_MAX_CACHED_CHUNKS`]. Release with [`rm3d_context_free`].
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_context_new() -> *mut Rm3dContext {
    guard(ptr::null_mut(), || {
        track_alloc();
        Box::into_raw(Box::new(Rm3dContext::default()))
    })
}

/// Creates a new context whose real chunk cache is capped at `max_chunks` (clamped to `>= 1`).
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_context_new_with_capacity(max_chunks: u32) -> *mut Rm3dContext {
    guard(ptr::null_mut(), || {
        track_alloc();
        let cap = usize::try_from(max_chunks).unwrap_or(DEFAULT_MAX_CACHED_CHUNKS);
        Box::into_raw(Box::new(Rm3dContext::with_capacity(cap)))
    })
}

/// Releases a context. Null is a no-op.
///
/// # Safety
///
/// `ctx` must be null or a live context not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_context_free(ctx: *mut Rm3dContext) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: per the contract `ctx` came from `Box::into_raw` and is freed once.
    drop(unsafe { Box::from_raw(ctx) });
    track_free();
}

/// Sets (or clears when `has_seed == 0`) the world seed used for speculative terrain generation.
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
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        let next = if has_seed != 0 {
            Some(WorldSeed(seed))
        } else {
            None
        };
        if ctx.world_seed != next {
            ctx.world_seed = next;
            ctx.spec_cache.clear();
            ctx.mesh_cache.clear();
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Sets the speculative generation radius in chunks around the player/camera (`0..=160`).
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_set_speculative_radius(
    ctx: *mut Rm3dContext,
    radius_chunks: u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        ctx.spec_radius = radius_chunks.min(MAX_SPECULATIVE_RADIUS);
        Rm3dStatus::Ok
    });
    status as i32
}

/// Generates up to `max_new_chunks` missing speculative chunks in parallel (`rayon`) within
/// `spec_radius` around `(center_cx, center_cz)`, writing the generated count to `out_generated`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
/// `out_generated` may be null or valid for an unaligned `u32` write.
#[unsafe(no_mangle)]
#[allow(clippy::similar_names)]
pub unsafe extern "C" fn rm3d_update_speculative(
    ctx: *mut Rm3dContext,
    dimension: i32,
    center_cx: i32,
    center_cz: i32,
    max_new_chunks: u32,
    out_generated: *mut u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };

        let Some(seed) = ctx.world_seed else {
            if !out_generated.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_generated.write_unaligned(0) };
            }
            return Rm3dStatus::Ok;
        };

        let budget = usize::try_from(max_new_chunks).unwrap_or(0);
        if budget == 0 || ctx.spec_radius == 0 {
            if !out_generated.is_null() {
                // SAFETY: non-null writable pointer.
                unsafe { out_generated.write_unaligned(0) };
            }
            return Rm3dStatus::Ok;
        }

        let r_max = i32::try_from(ctx.spec_radius).unwrap_or(0);
        let mut to_generate = Vec::with_capacity(budget.min(1024));

        // Expanding square rings around (center_cx, center_cz) so nearest terrain appears first!
        'rings: for r in 0..=r_max {
            for dz in -r..=r {
                let dx_step = if dz.abs() == r { 1 } else { (2 * r).max(1) };
                let mut dx = -r;
                while dx <= r {
                    let pos = ChunkPos::new(center_cx + dx, center_cz + dz);
                    let key = (dimension, pos);
                    if ctx.world_cache.peek_surface(dimension, pos).is_none()
                        && !ctx.spec_cache.contains_key(&key)
                    {
                        to_generate.push(pos);
                        if to_generate.len() >= budget {
                            break 'rings;
                        }
                    }
                    if dx_step == 0 {
                        break;
                    }
                    dx += dx_step;
                }
            }
        }

        let generated = generate_chunks_parallel(seed, dimension, &to_generate);
        let count = u32::try_from(generated.len()).unwrap_or(u32::MAX);

        // Trim speculative cache if exceeding RAM budget by dropping farthest chunks from center.
        if ctx.spec_cache.len() + generated.len() > MAX_SPECULATIVE_CACHE_CHUNKS {
            let center = ChunkPos::new(center_cx, center_cz);
            let keep_dist = ctx.spec_radius.saturating_add(16);
            ctx.spec_cache
                .retain(|&(d, p), _| d == dimension && p.chebyshev_distance(center) <= keep_dist);
        }

        for surface in generated {
            let pos = surface.pos();
            let epoch = ctx.next_spec_epoch();
            ctx.spec_cache.insert(
                (dimension, pos),
                SpecEntry {
                    surface,
                    mesh_epoch: epoch,
                },
            );
            ctx.drop_meshes_for(dimension, pos);
            ctx.invalidate_spec_neighbors(dimension, pos);
        }

        if !out_generated.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_generated.write_unaligned(count) };
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Renders a top-down 2D RGBA8 map image into `out_rgba` (`width * height * 4` bytes) in
/// parallel using `rayon`, overlaying real explored chunks seamlessly over speculative terrain.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_rgba` must be valid for writing `out_len` bytes.
#[unsafe(no_mangle)]
#[allow(
    clippy::too_many_arguments,
    clippy::similar_names,
    clippy::many_single_char_names
)]
pub unsafe extern "C" fn rm3d_render_2d_map(
    ctx: *const Rm3dContext,
    dimension: i32,
    center_x: f64,
    center_z: f64,
    blocks_per_pixel: f32,
    width: u32,
    height: u32,
    out_rgba: *mut u8,
    out_len: usize,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or a live context.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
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

        // SAFETY: `out_rgba` is non-null and valid for writing `expected_bytes` bytes.
        let out_slice = unsafe { slice::from_raw_parts_mut(out_rgba, expected_bytes) };
        let bpp = f64::from(blocks_per_pixel);
        let half_w = f64::from(width) * 0.5;
        let half_h = f64::from(height) * 0.5;
        #[allow(clippy::cast_possible_truncation)]
        let shade_step = (blocks_per_pixel.round() as i32).max(1);

        out_slice
            .par_chunks_mut(w * 4)
            .enumerate()
            .for_each(|(py, row)| {
                #[allow(clippy::cast_precision_loss)]
                let wz_f = center_z + (py as f64 - half_h) * bpp;
                #[allow(clippy::cast_possible_truncation)]
                let wz = wz_f.floor() as i32;
                let cz = wz >> 4;
                let lz = usize::try_from(wz & 15).unwrap_or(0);

                let nw_z = wz - shade_step;
                let nw_cz = nw_z >> 4;
                let nw_lz = usize::try_from(nw_z & 15).unwrap_or(0);

                for px in 0..w {
                    #[allow(clippy::cast_precision_loss)]
                    let wx_f = center_x + (px as f64 - half_w) * bpp;
                    #[allow(clippy::cast_possible_truncation)]
                    let wx = wx_f.floor() as i32;
                    let cx = wx >> 4;
                    let lx = usize::try_from(wx & 15).unwrap_or(0);

                    let pixel = if let Some((surf, is_real)) =
                        ctx.surface_at(dimension, ChunkPos::new(cx, cz))
                    {
                        let col = surf.column(lx, lz);
                        if col.is_void() {
                            [13, 19, 32, 255]
                        } else {
                            let nw_x = wx - shade_step;
                            let nw_y = ctx
                                .surface_at(dimension, ChunkPos::new(nw_x >> 4, nw_cz))
                                .map(|(s, _)| {
                                    s.column(usize::try_from(nw_x & 15).unwrap_or(0), nw_lz)
                                })
                                .filter(|c| !c.is_void())
                                .map_or(col.top_y, |c| c.top_y);
                            let dh = f32::from(col.top_y - nw_y).clamp(-6.0, 6.0);
                            let shade = 1.0 + dh * 0.045;
                            let [r, g, b, _] = col.rgba.to_le_bytes();
                            let mult = if is_real { shade } else { shade * 0.86 };
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let sr = (f32::from(r) * mult).clamp(0.0, 255.0) as u8;
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let sg = (f32::from(g) * mult).clamp(0.0, 255.0) as u8;
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let sb = (f32::from(b) * mult + if is_real { 0.0 } else { 8.0 })
                                .clamp(0.0, 255.0) as u8;
                            [sr, sg, sb, 255]
                        }
                    } else {
                        [13, 19, 32, 255]
                    };

                    let off = px * 4;
                    row[off..off + 4].copy_from_slice(&pixel);
                }
            });

        Rm3dStatus::Ok
    });
    status as i32
}

/// Feeds the current player pose into the context and writes derived info to `out`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
/// `out` must be null or valid for writing one [`Rm3dPlayerInfo`].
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
    out: *mut Rm3dPlayerInfo,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out.is_null() {
            return Rm3dStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        let state = PlayerState {
            x,
            y,
            z,
            yaw,
            pitch,
            dimension,
        };
        let Ok(summary) = state.summarize() else {
            return Rm3dStatus::InvalidArgument;
        };
        ctx.updates = ctx.updates.wrapping_add(1);
        ctx.last = Some(summary);
        let info = Rm3dPlayerInfo::from_summary(&summary, ctx.updates);
        // SAFETY: `out` is non-null and writable.
        unsafe { out.write_unaligned(info) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Decodes and ingests a compact `RM3B` v1 binary chunk batch into the context's real cache,
/// overriding any speculative chunk at the same coordinates and invalidating affected meshes.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
/// `data` must be null or valid for reading `len` bytes during the call.
/// `out_ingested` may be null or valid for an unaligned `u32` write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_ingest_chunks(
    ctx: *mut Rm3dContext,
    data: *const u8,
    len: usize,
    out_ingested: *mut u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if data.is_null() {
            return Rm3dStatus::NullPointer;
        }
        if isize::try_from(len).is_err() {
            return Rm3dStatus::InvalidArgument;
        }
        // SAFETY: non-null, `len <= isize::MAX`, readable for this call.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        let chunks = match decode_chunk_batch(bytes) {
            Ok(c) => c,
            Err(WireError::UnknownDimension(_)) => return Rm3dStatus::UnknownDimension,
            Err(_) => return Rm3dStatus::CorruptPayload,
        };

        let count = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        for chunk in chunks {
            let dim = chunk.dimension();
            let pos = chunk.pos();
            ctx.spec_cache.remove(&(dim, pos));
            let outcome = ctx.world_cache.upsert(chunk);
            for (inv_dim, inv_pos) in outcome.invalidated {
                ctx.drop_meshes_for(inv_dim, inv_pos);
                ctx.invalidate_spec_neighbors(inv_dim, inv_pos);
            }
        }
        if !out_ingested.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { out_ingested.write_unaligned(count) };
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Removes a single real chunk `(dimension, chunk_x, chunk_z)` from the cache if present.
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
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        let pos = ChunkPos::new(chunk_x, chunk_z);
        let invalidated = ctx.world_cache.remove(dimension, pos);
        for (dim, inv_pos) in invalidated {
            ctx.drop_meshes_for(dim, inv_pos);
            ctx.invalidate_spec_neighbors(dim, inv_pos);
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Returns the total number of resident chunks (real + speculative) in `dimension`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_resident_chunk_count(ctx: *const Rm3dContext, dimension: i32) -> u32 {
    guard(0, || {
        // SAFETY: per the contract `ctx` is null or a live context.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return 0;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return 0;
        };
        let real_count = ctx.world_cache.resident_count(dimension);
        let spec_only = ctx
            .spec_cache
            .keys()
            .filter(|&&(d, p)| d == dimension && ctx.world_cache.peek_surface(d, p).is_none())
            .count();
        u32::try_from(real_count + spec_only).unwrap_or(u32::MAX)
    })
}

/// Copies up to `cap` [`Rm3dChunkMeta`] entries (real + speculative) for `dimension` into
/// `out_buf` and writes the number of copied items to `out_written`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_buf` must be valid for `cap` unaligned writes when `cap > 0`.
/// `out_written` must be non-null and writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_copy_resident_chunks(
    ctx: *const Rm3dContext,
    dimension: i32,
    out_buf: *mut Rm3dChunkMeta,
    cap: u32,
    out_written: *mut u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or a live context.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out_written.is_null() || (cap > 0 && out_buf.is_null()) {
            return Rm3dStatus::NullPointer;
        }
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };

        let limit = usize::try_from(cap).unwrap_or(0);
        let mut written = 0usize;

        // Real explored chunks first (highest priority).
        for item in ctx.world_cache.resident_chunks(dimension) {
            if written >= limit {
                break;
            }
            let meta = Rm3dChunkMeta {
                mesh_epoch: item.mesh_epoch,
                chunk_x: item.pos.x,
                chunk_z: item.pos.z,
            };
            // SAFETY: `written < limit <= cap`.
            unsafe { out_buf.add(written).write_unaligned(meta) };
            written += 1;
        }

        // Speculative chunks that have not been overridden by a real chunk.
        for (&(d, pos), entry) in &ctx.spec_cache {
            if written >= limit {
                break;
            }
            if d != dimension || ctx.world_cache.peek_surface(d, pos).is_some() {
                continue;
            }
            let meta = Rm3dChunkMeta {
                mesh_epoch: entry.mesh_epoch,
                chunk_x: pos.x,
                chunk_z: pos.z,
            };
            // SAFETY: `written < limit <= cap`.
            unsafe { out_buf.add(written).write_unaligned(meta) };
            written += 1;
        }

        let written_u32 = u32::try_from(written).unwrap_or(u32::MAX);
        // SAFETY: `out_written` checked non-null above.
        unsafe { out_written.write_unaligned(written_u32) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Builds (or retrieves from cache) the 3D surface mesh of `(dimension, chunk_x, chunk_z)` at
/// `lod` (`0..=4`), seamlessly combining real explored chunks and speculative seed terrain.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_build_chunk_mesh(
    ctx: *mut Rm3dContext,
    dimension: i32,
    chunk_x: i32,
    chunk_z: i32,
    lod: u8,
) -> *mut Rm3dMesh {
    guard(ptr::null_mut(), || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return ptr::null_mut();
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return ptr::null_mut();
        };
        let Some(lod) = LodLevel::from_u8(lod) else {
            return ptr::null_mut();
        };
        let pos = ChunkPos::new(chunk_x, chunk_z);

        let is_real = ctx.world_cache.get_surface(dimension, pos).is_some();
        if !is_real && !ctx.spec_cache.contains_key(&(dimension, pos)) {
            return ptr::null_mut();
        }

        if is_real && ctx.world_cache.clear_dirty(dimension, pos) {
            ctx.drop_meshes_for(dimension, pos);
        }

        let mkey = (dimension, pos, lod);
        if let Some(cached) = ctx.mesh_cache.get(&mkey) {
            ctx.mesh_hits += 1;
            return into_mesh_handle(cached.clone());
        }

        ctx.mesh_misses += 1;
        let mut scratch = std::mem::take(&mut ctx.scratch_mesh);
        let built_ok = {
            let Some((center, _)) = ctx.surface_at(dimension, pos) else {
                ctx.scratch_mesh = scratch;
                return ptr::null_mut();
            };
            let neighbors = ctx.combined_neighbors(dimension, pos);
            build_surface_mesh(center, &neighbors, MeshOptions::for_lod(lod), &mut scratch).is_ok()
        };
        if !built_ok {
            ctx.scratch_mesh = scratch;
            return ptr::null_mut();
        }

        let shared = SharedMeshData::from_buffer(&scratch);
        ctx.scratch_mesh = scratch;
        ctx.mesh_cache.insert(mkey, shared.clone());
        into_mesh_handle(shared)
    })
}

/// Builds the static 3D directional player marker mesh (pointing toward `+Z`, `yaw = 0`).
#[unsafe(no_mangle)]
pub extern "C" fn rm3d_build_player_marker() -> *mut Rm3dMesh {
    guard(ptr::null_mut(), || {
        let mut buf = MeshBuffer::new();
        if build_player_marker(&mut buf).is_err() {
            return ptr::null_mut();
        }
        into_mesh_handle(SharedMeshData::from_buffer(&buf))
    })
}

/// Writes current chunk and mesh cache statistics to `out`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out` must be null or valid for an unaligned [`Rm3dCacheStats`] write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_cache_stats(
    ctx: *const Rm3dContext,
    out: *mut Rm3dCacheStats,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or a live context.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return Rm3dStatus::NullPointer;
        };
        if out.is_null() {
            return Rm3dStatus::NullPointer;
        }
        let ws = ctx.world_cache.stats();
        let stats = Rm3dCacheStats {
            chunk_hits: ws.hits,
            chunk_misses: ws.misses,
            chunk_evictions: ws.evictions,
            mesh_hits: ctx.mesh_hits,
            mesh_misses: ctx.mesh_misses,
            cached_chunks: u32::try_from(ws.cached_chunks).unwrap_or(u32::MAX),
            dirty_chunks: u32::try_from(ws.dirty_chunks).unwrap_or(u32::MAX),
            cached_meshes: u32::try_from(ctx.mesh_cache.len()).unwrap_or(u32::MAX),
            speculative_chunks: u32::try_from(ctx.spec_cache.len()).unwrap_or(u32::MAX),
        };
        // SAFETY: `out` is non-null and writable.
        unsafe { out.write_unaligned(stats) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Clears all cached chunks (real and speculative), cached meshes, and counters in `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_cache_clear(ctx: *mut Rm3dContext) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or exclusively accessed.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        ctx.world_cache.clear();
        ctx.spec_cache.clear();
        ctx.mesh_cache.clear();
        ctx.mesh_hits = 0;
        ctx.mesh_misses = 0;
        ctx.scratch_mesh.clear();
        Rm3dStatus::Ok
    });
    status as i32
}

/// Pointer to interleaved vertex bytes (`28 * vertex_count` bytes), or null for a null handle.
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_vertex_ptr(mesh: *const Rm3dMesh) -> *const u8 {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(ptr::null(), |m| m.data.vertex_bytes.as_ptr())
}

/// Length of the vertex buffer in bytes (`0` for a null handle).
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_vertex_bytes_len(mesh: *const Rm3dMesh) -> usize {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(0, |m| m.data.vertex_bytes.len())
}

/// Number of 28-byte vertices in `mesh` (`0` for a null handle).
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_vertex_count(mesh: *const Rm3dMesh) -> u32 {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(0, |m| m.data.vertex_count)
}

/// Pointer to native-endian `u32` triangle indices, or null for a null handle.
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_index_ptr(mesh: *const Rm3dMesh) -> *const u8 {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(ptr::null(), |m| m.data.index_bytes.as_ptr())
}

/// Length of the index buffer in bytes (`4 * index_count`, or `0` for a null handle).
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_index_bytes_len(mesh: *const Rm3dMesh) -> usize {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(0, |m| m.data.index_bytes.len())
}

/// Number of `u32` triangle indices in `mesh` (`0` for a null handle).
///
/// # Safety
///
/// `mesh` must be null or a live [`Rm3dMesh`] handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_index_count(mesh: *const Rm3dMesh) -> u32 {
    // SAFETY: per the contract `mesh` is null or a live handle.
    unsafe { mesh.as_ref() }.map_or(0, |m| m.data.index_count)
}

/// Releases a mesh handle. Null is a no-op.
///
/// # Safety
///
/// `mesh` must be null or a handle returned by [`rm3d_build_chunk_mesh`] /
/// [`rm3d_build_player_marker`] not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_mesh_free(mesh: *mut Rm3dMesh) {
    if mesh.is_null() {
        return;
    }
    // SAFETY: per the contract `mesh` came from `Box::into_raw` once.
    drop(unsafe { Box::from_raw(mesh) });
    track_free();
}

/// Maps a dimension registry key (UTF-8, not NUL-terminated) to its id.
///
/// # Safety
///
/// `key` must be null or valid for reading `len` bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_dimension_from_key(key: *const u8, len: usize) -> i32 {
    guard(DIMENSION_INVALID_INPUT, || {
        if key.is_null() || isize::try_from(len).is_err() {
            return DIMENSION_INVALID_INPUT;
        }
        // SAFETY: non-null, `len <= isize::MAX`, readable during this call.
        let bytes = unsafe { slice::from_raw_parts(key, len) };
        match str::from_utf8(bytes) {
            Ok(text) => Dimension::from_key(text).map_or(DIMENSION_UNKNOWN, Dimension::id),
            Err(_) => DIMENSION_INVALID_INPUT,
        }
    })
}

/// Returns a human-readable UTF-8 summary of the last successful update, or null.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_context_describe(ctx: *const Rm3dContext) -> *mut Rm3dBytes {
    guard(ptr::null_mut(), || {
        // SAFETY: per the contract `ctx` is null or a live context.
        let Some(ctx) = (unsafe { ctx.as_ref() }) else {
            return ptr::null_mut();
        };
        match &ctx.last {
            Some(summary) => into_bytes_handle(
                describe(summary, ctx.updates, ctx.world_cache.stats().cached_chunks).into_bytes(),
            ),
            None => ptr::null_mut(),
        }
    })
}

/// Pointer to the first byte of a buffer (null for a null handle). Valid until freed.
///
/// # Safety
///
/// `bytes` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_ptr(bytes: *const Rm3dBytes) -> *const u8 {
    // SAFETY: per the contract `bytes` is null or a live handle.
    match unsafe { bytes.as_ref() } {
        Some(b) => b.data.as_ptr(),
        None => ptr::null(),
    }
}

/// Length of a buffer in bytes (0 for a null handle).
///
/// # Safety
///
/// `bytes` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_len(bytes: *const Rm3dBytes) -> usize {
    // SAFETY: per the contract `bytes` is null or a live handle.
    unsafe { bytes.as_ref() }.map_or(0, |b| b.data.len())
}

/// Releases a buffer. Null is a no-op.
///
/// # Safety
///
/// `bytes` must be null or a live handle not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_free(bytes: *mut Rm3dBytes) {
    if bytes.is_null() {
        return;
    }
    // SAFETY: per the contract `bytes` came from `Box::into_raw` once.
    drop(unsafe { Box::from_raw(bytes) });
    track_free();
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use map_core::{
        ChunkData, ChunkSection, SectionLight, SectionVoxels, VoxelMaterial, encode_chunk_batch,
    };
    use map_mesh::{VERTEX_STRIDE, pack_rgba};
    use std::sync::{Mutex, MutexGuard};

    static COUNTER_LOCK: Mutex<()> = Mutex::new(());

    fn lock() -> MutexGuard<'static, ()> {
        COUNTER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn uniform_chunk(cx: i32, cz: i32, sec_y: i32, rgba: u32) -> ChunkData {
        ChunkData::new(
            Dimension::Overworld,
            ChunkPos::new(cx, cz),
            vec![ChunkSection {
                section_y: sec_y,
                voxels: SectionVoxels::Uniform(VoxelMaterial::solid(rgba, 0)),
                light: SectionLight::Dark,
            }],
        )
        .unwrap()
    }

    #[test]
    fn abi_version_and_constants_are_pinned() {
        assert_eq!(ABI_VERSION, 4);
        assert_eq!(rm3d_abi_version(), 4);
        assert_eq!(DIMENSION_UNKNOWN, -1);
        assert_eq!(DIMENSION_INVALID_INPUT, -2);
        assert_eq!(FLAG_IN_BUILD_RANGE, 1);
    }

    #[test]
    fn speculative_generation_real_override_and_2d_render() {
        let _g = lock();
        let before = rm3d_live_objects();
        let ctx = rm3d_context_new();

        // Set seed + small radius = 3 -> 7×7 = 49 speculative chunks.
        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_set_world_seed(ctx, 1, 123_456_789) }, 0);
        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_set_speculative_radius(ctx, 3) }, 0);

        let mut generated = 0u32;
        // SAFETY: live ctx and writable out_generated.
        let rc = unsafe { rm3d_update_speculative(ctx, 0, 0, 0, 100, &raw mut generated) };
        assert_eq!(rc, 0);
        assert_eq!(generated, 49);

        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 0) }, 49);

        // Speculative chunk (0, 0) can be meshed directly in 3D!
        // SAFETY: live ctx.
        let spec_mesh = unsafe { rm3d_build_chunk_mesh(ctx, 0, 0, 0, 0) };
        assert!(!spec_mesh.is_null());
        // SAFETY: live mesh.
        unsafe {
            assert!(rm3d_mesh_vertex_count(spec_mesh) >= 4);
            rm3d_mesh_free(spec_mesh);
        }

        // Ingesting a real chunk at (0, 0) overrides the speculative chunk (total count stays 49).
        let bright_red = pack_rgba(255, 0, 0, 255);
        let batch = encode_chunk_batch(&[uniform_chunk(0, 0, 5, bright_red)]);
        // SAFETY: live ctx and valid slice.
        let ingest_res =
            unsafe { rm3d_ingest_chunks(ctx, batch.as_ptr(), batch.len(), ptr::null_mut()) };
        assert_eq!(ingest_res, 0);
        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 0) }, 49);

        // Render 2D top-down map centred at (8, 8) (inside real chunk (0, 0)): center pixel MUST be red!
        let mut rgba_buf = vec![0u8; 32 * 32 * 4];
        // SAFETY: live ctx and valid RGBA output buffer.
        let r2d = unsafe {
            rm3d_render_2d_map(
                ctx,
                0,
                8.0,
                8.0,
                1.0,
                32,
                32,
                rgba_buf.as_mut_ptr(),
                rgba_buf.len(),
            )
        };
        assert_eq!(r2d, 0);
        let center_off = (16 * 32 + 16) * 4;
        assert_eq!(rgba_buf[center_off], 255);
        assert_eq!(rgba_buf[center_off + 1], 0);
        assert_eq!(rgba_buf[center_off + 2], 0);
        assert_eq!(rgba_buf[center_off + 3], 255);

        let mut stats = Rm3dCacheStats::default();
        // SAFETY: live ctx and writable stats.
        assert_eq!(unsafe { rm3d_cache_stats(ctx, &raw mut stats) }, 0);
        assert_eq!(stats.cached_chunks, 1);
        assert_eq!(stats.speculative_chunks, 48);

        // SAFETY: release ctx.
        unsafe { rm3d_context_free(ctx) };
        assert_eq!(rm3d_live_objects(), before);
    }

    #[test]
    fn player_marker_and_context_lifecycle() {
        let _g = lock();
        let before = rm3d_live_objects();
        let ctx = rm3d_context_new();
        let mut out = Rm3dPlayerInfo::default();
        // SAFETY: live ctx and out.
        let st = unsafe { rm3d_player_update(ctx, 10.5, 64.0, -20.0, 90.0, 10.0, 0, &raw mut out) };
        assert_eq!(st, 0);
        assert_eq!(out.block_x, 10);
        assert_eq!(out.dimension, 0);

        let marker = rm3d_build_player_marker();
        assert!(!marker.is_null());
        // SAFETY: live marker.
        unsafe {
            assert_eq!(rm3d_mesh_vertex_count(marker), 24);
            assert_eq!(rm3d_mesh_vertex_bytes_len(marker), 24 * VERTEX_STRIDE);
            rm3d_mesh_free(marker);
            rm3d_context_free(ctx);
        }
        assert_eq!(rm3d_live_objects(), before);
    }
}
