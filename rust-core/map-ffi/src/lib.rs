//! C-ABI bridge between the RustMap3D core and the Java 22+ Foreign Function & Memory API.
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
//! * Memory passed *in* by Java (strings, chunk batch buffers, out-structs, chunk-meta arrays)
//!   is only borrowed for the duration of the call and never retained.
//! * An [`Rm3dContext`] is not thread-safe: the caller must serialise calls per context.
//!
//! See `docs/en/ffi-abi.md` for the full ABI description.

#![allow(unsafe_code)] // This crate *is* the unsafe boundary; every block is documented.

use core::{ptr, slice, str};
use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use map_core::{
    ChunkPos, Dimension, PlayerState, PlayerSummary, WireError, WorldCache, decode_chunk_batch,
};
use map_mesh::{LodLevel, MeshBuffer, MeshOptions, build_player_marker, build_surface_mesh};

/// Version of this ABI. Bumped on every incompatible change; checked by Java at load time.
pub const ABI_VERSION: u32 = 3;

/// Default maximum number of chunks kept in a context's [`WorldCache`].
pub const DEFAULT_MAX_CACHED_CHUNKS: usize = 4096;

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

/// Player information written by [`rm3d_player_update`]. 56 bytes, 4-byte aligned,
/// no padding. Field order is part of the ABI.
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

/// Chunk & mesh cache counters written by [`rm3d_cache_stats`]. 56 bytes, 8-byte aligned,
/// zero implicit padding.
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
    /// Chunks currently stored in the cache.
    pub cached_chunks: u32,
    /// Chunks currently marked dirty (pending mesh rebuild).
    pub dirty_chunks: u32,
    /// Built `(dimension, chunk, lod)` meshes currently cached.
    pub cached_meshes: u32,
    /// Reserved for 8-byte tail alignment (always `0`).
    pub reserved: u32,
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

type MeshCacheKey = (Dimension, ChunkPos, LodLevel);

/// Opaque per-session state owned by Java through a raw pointer.
#[derive(Debug)]
pub struct Rm3dContext {
    last: Option<PlayerSummary>,
    updates: u32,
    world_cache: WorldCache,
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
            mesh_cache: BTreeMap::new(),
            mesh_hits: 0,
            mesh_misses: 0,
            scratch_mesh: MeshBuffer::new(),
        }
    }

    fn drop_meshes_for(&mut self, dimension: Dimension, pos: ChunkPos) {
        for lod in LodLevel::ALL {
            self.mesh_cache.remove(&(dimension, pos, lod));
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

/// Runs `f`, converting a panic into `on_panic` so that no unwind crosses the C boundary.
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

/// Creates a new context whose chunk cache is capped at `max_chunks` (clamped to `>= 1`).
/// Release with [`rm3d_context_free`].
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
/// `ctx` must be null or a pointer returned by [`rm3d_context_new`] /
/// [`rm3d_context_new_with_capacity`] that has not been released yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_context_free(ctx: *mut Rm3dContext) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: per the contract `ctx` came from `Box::into_raw` and is freed once.
    drop(unsafe { Box::from_raw(ctx) });
    track_free();
}

/// Feeds the current player pose into the context and writes derived info to `out`.
///
/// Returns an [`Rm3dStatus`] code. On any error the context and `*out` are left unchanged.
///
/// # Safety
///
/// `ctx` must be null or a live context not used concurrently from another thread.
/// `out` must be null or valid for writing one [`Rm3dPlayerInfo`] (no alignment required).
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
        // SAFETY: per the contract `ctx` is null or a live, exclusively accessed context.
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
        // SAFETY: `out` is non-null and, per the contract, valid for an unaligned write.
        unsafe { out.write_unaligned(info) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Decodes and ingests a compact `RM3B` v1 binary chunk batch into the context's cache,
/// invalidating affected chunk and neighbour meshes.
///
/// `out_ingested` may be null if the caller does not need the count.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
/// `data` must be null or valid for reading `len` bytes during the call.
/// `out_ingested` must be null or valid for an unaligned `u32` write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_ingest_chunks(
    ctx: *mut Rm3dContext,
    data: *const u8,
    len: usize,
    out_ingested: *mut u32,
) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or a live, exclusively accessed context.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        if data.is_null() {
            return Rm3dStatus::NullPointer;
        }
        if isize::try_from(len).is_err() {
            return Rm3dStatus::InvalidArgument;
        }
        // SAFETY: non-null, `len <= isize::MAX`, and readable for the duration of the call.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        let chunks = match decode_chunk_batch(bytes) {
            Ok(c) => c,
            Err(WireError::UnknownDimension(_)) => return Rm3dStatus::UnknownDimension,
            Err(_) => return Rm3dStatus::CorruptPayload,
        };

        let count = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        for chunk in chunks {
            let outcome = ctx.world_cache.upsert(chunk);
            for (dim, pos) in outcome.invalidated {
                ctx.drop_meshes_for(dim, pos);
            }
        }
        if !out_ingested.is_null() {
            // SAFETY: caller guarantees `out_ingested` is writable when non-null.
            unsafe { out_ingested.write_unaligned(count) };
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Removes a single chunk `(dimension, chunk_x, chunk_z)` from the cache if present and
/// invalidates its cardinal neighbours' cached meshes.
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
        // SAFETY: per the contract `ctx` is null or a live, exclusively accessed context.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        let Some(dimension) = Dimension::from_id(dimension) else {
            return Rm3dStatus::UnknownDimension;
        };
        let invalidated = ctx
            .world_cache
            .remove(dimension, ChunkPos::new(chunk_x, chunk_z));
        for (dim, pos) in invalidated {
            ctx.drop_meshes_for(dim, pos);
        }
        Rm3dStatus::Ok
    });
    status as i32
}

/// Returns the number of cached chunks in `dimension` (`0` if `ctx` is null or `dimension` is
/// invalid).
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
        u32::try_from(ctx.world_cache.resident_count(dimension)).unwrap_or(u32::MAX)
    })
}

/// Copies up to `cap` [`Rm3dChunkMeta`] entries for `dimension` into `out_buf` and writes the
/// number of copied items to `out_written`.
///
/// When `cap == 0`, `out_buf` may be null and `0` is written to `out_written`.
///
/// # Safety
///
/// `ctx` must be null or a live context not mutated concurrently.
/// `out_buf` must be valid for `cap` unaligned [`Rm3dChunkMeta`] writes whenever `cap > 0`.
/// `out_written` must be null or valid for an unaligned `u32` write.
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

        let list = ctx.world_cache.resident_chunks(dimension);
        let limit = usize::try_from(cap).unwrap_or(0).min(list.len());
        for (idx, item) in list.iter().take(limit).enumerate() {
            let meta = Rm3dChunkMeta {
                mesh_epoch: item.mesh_epoch,
                chunk_x: item.pos.x,
                chunk_z: item.pos.z,
            };
            // SAFETY: `idx < limit <= cap` and `out_buf` is valid for `cap` unaligned writes.
            unsafe { out_buf.add(idx).write_unaligned(meta) };
        }
        let written = u32::try_from(limit).unwrap_or(u32::MAX);
        // SAFETY: `out_written` was checked non-null above.
        unsafe { out_written.write_unaligned(written) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Builds (or retrieves from cache) the 3D surface mesh of `(dimension, chunk_x, chunk_z)` at
/// `lod` (`0..=4`), returning an owned handle or null if the chunk is absent or arguments are
/// invalid. Release with [`rm3d_mesh_free`].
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
        // SAFETY: per the contract `ctx` is null or a live, exclusively accessed context.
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

        // Touch the chunk in WorldCache first (updates LRU timestamp + hit/miss counters).
        if ctx.world_cache.get_surface(dimension, pos).is_none() {
            return ptr::null_mut();
        }

        if ctx.world_cache.clear_dirty(dimension, pos) {
            ctx.drop_meshes_for(dimension, pos);
        }

        let mkey = (dimension, pos, lod);
        if let Some(cached) = ctx.mesh_cache.get(&mkey) {
            ctx.mesh_hits += 1;
            return into_mesh_handle(cached.clone());
        }

        ctx.mesh_misses += 1;
        {
            let Some(center) = ctx.world_cache.peek_surface(dimension, pos) else {
                return ptr::null_mut();
            };
            let neighbors = ctx.world_cache.neighbors(dimension, pos);
            if build_surface_mesh(
                center,
                &neighbors,
                MeshOptions::for_lod(lod),
                &mut ctx.scratch_mesh,
            )
            .is_err()
            {
                return ptr::null_mut();
            }
        }

        let shared = SharedMeshData::from_buffer(&ctx.scratch_mesh);
        ctx.mesh_cache.insert(mkey, shared.clone());
        into_mesh_handle(shared)
    })
}

/// Builds the static 3D directional player marker mesh (pointing toward `+Z`, `yaw = 0`).
/// Release with [`rm3d_mesh_free`].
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
            reserved: 0,
        };
        // SAFETY: `out` is non-null and writable for one `Rm3dCacheStats`.
        unsafe { out.write_unaligned(stats) };
        Rm3dStatus::Ok
    });
    status as i32
}

/// Clears all cached chunks, cached meshes, and cache statistics in `ctx`.
///
/// # Safety
///
/// `ctx` must be null or a live context accessed exclusively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_cache_clear(ctx: *mut Rm3dContext) -> i32 {
    let status = guard(Rm3dStatus::Panic, || {
        // SAFETY: per the contract `ctx` is null or a live, exclusively accessed context.
        let Some(ctx) = (unsafe { ctx.as_mut() }) else {
            return Rm3dStatus::NullPointer;
        };
        ctx.world_cache.clear();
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
    // SAFETY: per the contract `mesh` came from `Box::into_raw` in `into_mesh_handle` once.
    drop(unsafe { Box::from_raw(mesh) });
    track_free();
}

/// Maps a dimension registry key (UTF-8, not NUL-terminated) to its id.
///
/// Returns the id (`>= 0`), [`DIMENSION_UNKNOWN`] or [`DIMENSION_INVALID_INPUT`].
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
        // SAFETY: non-null, `len <= isize::MAX`, and the caller guarantees `len` readable
        // bytes that stay valid and unmodified during this call.
        let bytes = unsafe { slice::from_raw_parts(key, len) };
        match str::from_utf8(bytes) {
            Ok(text) => Dimension::from_key(text).map_or(DIMENSION_UNKNOWN, Dimension::id),
            Err(_) => DIMENSION_INVALID_INPUT,
        }
    })
}

/// Returns a human-readable UTF-8 summary of the last successful update, or null if there
/// was none (or `ctx` is null). Release with [`rm3d_bytes_free`].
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
/// `bytes` must be null or a handle that has not been released yet; neither it nor the
/// pointer from [`rm3d_bytes_ptr`] may be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rm3d_bytes_free(bytes: *mut Rm3dBytes) {
    if bytes.is_null() {
        return;
    }
    // SAFETY: per the contract `bytes` came from `Box::into_raw` in `into_bytes_handle`
    // and ownership is transferred back exactly once.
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

    /// Serialises tests that observe the global live-object counter.
    static COUNTER_LOCK: Mutex<()> = Mutex::new(());

    fn lock() -> MutexGuard<'static, ()> {
        COUNTER_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn update(ctx: *mut Rm3dContext, x: f64, dim: i32, out: &mut Rm3dPlayerInfo) -> i32 {
        // SAFETY: test passes a live context and a valid out pointer (or null on purpose).
        unsafe { rm3d_player_update(ctx, x, 64.0, -20.0, 90.0, 10.0, dim, out) }
    }

    fn read_bytes(handle: *const Rm3dBytes) -> String {
        // SAFETY: handle is live; ptr/len describe its initialised buffer.
        unsafe {
            let p = rm3d_bytes_ptr(handle);
            let len = rm3d_bytes_len(handle);
            String::from_utf8(slice::from_raw_parts(p, len).to_vec()).unwrap()
        }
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
        assert_eq!(ABI_VERSION, 3);
        assert_eq!(rm3d_abi_version(), 3);
        assert_eq!(DEFAULT_MAX_CACHED_CHUNKS, 4096);
        assert_eq!(DIMENSION_UNKNOWN, -1);
        assert_eq!(DIMENSION_INVALID_INPUT, -2);
        assert_eq!(FLAG_IN_BUILD_RANGE, 1);
    }

    #[test]
    fn context_lifecycle_tracks_live_objects() {
        let _g = lock();
        let before = rm3d_live_objects();
        let ctx = rm3d_context_new();
        assert!(!ctx.is_null());
        assert_eq!(rm3d_live_objects(), before + 1);
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
        assert_eq!(rm3d_live_objects(), before);
        // SAFETY: null is explicitly allowed.
        unsafe { rm3d_context_free(ptr::null_mut()) };
        assert_eq!(rm3d_live_objects(), before);
    }

    #[test]
    fn player_marker_mesh_handle_is_valid_and_freeable() {
        let _g = lock();
        let before = rm3d_live_objects();
        let marker = rm3d_build_player_marker();
        assert!(!marker.is_null());
        assert_eq!(rm3d_live_objects(), before + 1);
        // SAFETY: live marker mesh handle.
        unsafe {
            assert_eq!(rm3d_mesh_vertex_count(marker), 24);
            assert_eq!(rm3d_mesh_vertex_bytes_len(marker), 24 * VERTEX_STRIDE);
            assert_eq!(rm3d_mesh_index_count(marker), 24);
            assert_eq!(rm3d_mesh_index_bytes_len(marker), 96);
            rm3d_mesh_free(marker);
        }
        assert_eq!(rm3d_live_objects(), before);
    }

    #[test]
    fn resident_chunks_and_remove_chunk_work_across_ffi() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let batch = encode_chunk_batch(&[
            uniform_chunk(0, 0, 4, pack_rgba(10, 20, 30, 255)),
            uniform_chunk(1, 0, 4, pack_rgba(40, 50, 60, 255)),
        ]);
        // SAFETY: live ctx and valid slice.
        let rc = unsafe { rm3d_ingest_chunks(ctx, batch.as_ptr(), batch.len(), ptr::null_mut()) };
        assert_eq!(rc, 0);

        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 0) }, 2);
        // SAFETY: live ctx, empty dimension.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 1) }, 0);
        // SAFETY: null / unknown dimension return 0.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ptr::null(), 0) }, 0);
        // SAFETY: live ctx, invalid dimension.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 99) }, 0);

        let mut metas = [Rm3dChunkMeta::default(); 4];
        let mut written = 0u32;
        // SAFETY: live ctx, writable metas buffer of capacity 4.
        let copy_rc =
            unsafe { rm3d_copy_resident_chunks(ctx, 0, metas.as_mut_ptr(), 4, &raw mut written) };
        assert_eq!(copy_rc, 0);
        assert_eq!(written, 2);
        assert_eq!(metas[0].chunk_x, 0);
        assert_eq!(metas[1].chunk_x, 1);
        let epoch_before = metas[0].mesh_epoch;
        assert!(epoch_before >= 1);

        // Zero-capacity call with null buffer is legal.
        // SAFETY: cap == 0 permits null out_buf.
        let zero_rc =
            unsafe { rm3d_copy_resident_chunks(ctx, 0, ptr::null_mut(), 0, &raw mut written) };
        assert_eq!(zero_rc, 0);
        assert_eq!(written, 0);

        // Error checks on copy_resident_chunks and remove_chunk.
        // SAFETY: testing null and invalid dimension error returns.
        unsafe {
            assert_eq!(
                rm3d_copy_resident_chunks(ptr::null(), 0, ptr::null_mut(), 0, &raw mut written),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_copy_resident_chunks(ctx, 0, ptr::null_mut(), 2, &raw mut written),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_copy_resident_chunks(ctx, 0, metas.as_mut_ptr(), 2, ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_copy_resident_chunks(ctx, 99, metas.as_mut_ptr(), 2, &raw mut written),
                Rm3dStatus::UnknownDimension as i32
            );
            assert_eq!(
                rm3d_remove_chunk(ptr::null_mut(), 0, 0, 0),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_remove_chunk(ctx, 99, 0, 0),
                Rm3dStatus::UnknownDimension as i32
            );
        }

        // Removing (1, 0) drops resident count to 1 and bumps (0, 0)'s mesh_epoch!
        // SAFETY: live ctx.
        let rem_rc = unsafe { rm3d_remove_chunk(ctx, 0, 1, 0) };
        assert_eq!(rem_rc, 0);
        // SAFETY: live ctx.
        assert_eq!(unsafe { rm3d_resident_chunk_count(ctx, 0) }, 1);
        // SAFETY: live ctx and writable buffer.
        let copy_rc2 =
            unsafe { rm3d_copy_resident_chunks(ctx, 0, metas.as_mut_ptr(), 4, &raw mut written) };
        assert_eq!(copy_rc2, 0);
        assert_eq!(written, 1);
        assert!(metas[0].mesh_epoch > epoch_before);

        // SAFETY: release ctx.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn player_update_writes_info() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let mut out = Rm3dPlayerInfo::default();
        assert_eq!(update(ctx, 100.5, 0, &mut out), Rm3dStatus::Ok as i32);
        let expected = Rm3dPlayerInfo {
            block_x: 100,
            block_y: 64,
            block_z: -20,
            chunk_x: 6,
            chunk_z: -2,
            region_x: 0,
            region_z: -1,
            section_y: 4,
            facing: 1,
            dimension: 0,
            flags: FLAG_IN_BUILD_RANGE,
            update_count: 1,
            yaw: 90.0,
            pitch: 10.0,
        };
        assert_eq!(out, expected);
        assert_eq!(update(ctx, 100.5, 0, &mut out), 0);
        assert_eq!(out.update_count, 2);
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn player_update_flags_outside_build_range() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let mut out = Rm3dPlayerInfo::default();
        // SAFETY: live ctx, valid out.
        let status = unsafe { rm3d_player_update(ctx, 0.0, 300.0, 0.0, 0.0, 0.0, 1, &raw mut out) };
        assert_eq!(status, 0);
        assert_eq!(out.flags, 0);
        assert_eq!(out.dimension, 1);
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn player_update_errors_leave_state_untouched() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let mut out = Rm3dPlayerInfo::default();
        assert_eq!(
            update(ptr::null_mut(), 0.0, 0, &mut out),
            Rm3dStatus::NullPointer as i32
        );
        // SAFETY: deliberately null out pointer.
        let null_out =
            unsafe { rm3d_player_update(ctx, 0.0, 0.0, 0.0, 0.0, 0.0, 0, ptr::null_mut()) };
        assert_eq!(null_out, Rm3dStatus::NullPointer as i32);
        assert_eq!(
            update(ctx, 0.0, 7, &mut out),
            Rm3dStatus::UnknownDimension as i32
        );
        assert_eq!(
            update(ctx, f64::NAN, 0, &mut out),
            Rm3dStatus::InvalidArgument as i32
        );
        assert_eq!(out, Rm3dPlayerInfo::default());
        // SAFETY: live ctx.
        assert!(unsafe { rm3d_context_describe(ctx) }.is_null());
        assert_eq!(update(ctx, 0.0, 0, &mut out), 0);
        assert_eq!(out.update_count, 1, "failed calls must not count");
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn player_update_accepts_unaligned_out() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let mut storage = [0u8; size_of::<Rm3dPlayerInfo>() + 1];
        // Deliberately misaligned: the ABI promises unaligned writes are fine.
        #[allow(clippy::cast_ptr_alignment)]
        let out = storage[1..].as_mut_ptr().cast::<Rm3dPlayerInfo>();
        // SAFETY: `out` points to 56 writable bytes; the function performs unaligned writes.
        let status = unsafe { rm3d_player_update(ctx, 1.0, 2.0, 3.0, 0.0, 0.0, 2, out) };
        assert_eq!(status, 0);
        // SAFETY: just written by the call above.
        let info = unsafe { out.read_unaligned() };
        assert_eq!(
            (info.block_x, info.block_y, info.block_z, info.dimension),
            (1, 2, 3, 2)
        );
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn describe_returns_owned_utf8() {
        let _g = lock();
        let ctx = rm3d_context_new();
        let mut out = Rm3dPlayerInfo::default();
        assert_eq!(update(ctx, -0.5, 0, &mut out), 0);
        let before = rm3d_live_objects();
        // SAFETY: live ctx.
        let handle = unsafe { rm3d_context_describe(ctx) };
        assert!(!handle.is_null());
        assert_eq!(rm3d_live_objects(), before + 1);
        assert_eq!(
            read_bytes(handle),
            "[minecraft:overworld] block (-1, 64, -20) chunk (-1, -2) region (-1, -1) \
             section 4 facing west yaw 90.0 pitch 10.0 updates 1 cached_chunks 0"
        );
        // SAFETY: handle is live and released exactly once.
        unsafe { rm3d_bytes_free(handle) };
        assert_eq!(rm3d_live_objects(), before);
        // SAFETY: ctx is live and released exactly once.
        unsafe { rm3d_context_free(ctx) };
    }

    #[test]
    fn bytes_and_mesh_functions_accept_null() {
        let _g = lock();
        let before = rm3d_live_objects();
        // SAFETY: null handles are explicitly allowed on all getters and free functions.
        unsafe {
            assert!(rm3d_bytes_ptr(ptr::null()).is_null());
            assert_eq!(rm3d_bytes_len(ptr::null()), 0);
            rm3d_bytes_free(ptr::null_mut());
            assert!(rm3d_context_describe(ptr::null()).is_null());

            assert!(rm3d_mesh_vertex_ptr(ptr::null()).is_null());
            assert_eq!(rm3d_mesh_vertex_bytes_len(ptr::null()), 0);
            assert_eq!(rm3d_mesh_vertex_count(ptr::null()), 0);
            assert!(rm3d_mesh_index_ptr(ptr::null()).is_null());
            assert_eq!(rm3d_mesh_index_bytes_len(ptr::null()), 0);
            assert_eq!(rm3d_mesh_index_count(ptr::null()), 0);
            rm3d_mesh_free(ptr::null_mut());

            assert!(rm3d_build_chunk_mesh(ptr::null_mut(), 0, 0, 0, 0).is_null());
            assert_eq!(
                rm3d_cache_clear(ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_cache_stats(ptr::null(), ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
        }
        assert_eq!(rm3d_live_objects(), before);
    }

    #[test]
    fn chunk_ingestion_mesh_caching_neighbor_invalidation_and_eviction() {
        let _g = lock();
        let before = rm3d_live_objects();
        let ctx = rm3d_context_new_with_capacity(2);
        assert_eq!(rm3d_live_objects(), before + 1);

        let green = pack_rgba(50, 180, 60, 255);
        let batch1 = encode_chunk_batch(&[uniform_chunk(0, 0, 4, green)]);
        let mut ingested = 0u32;
        // SAFETY: live ctx, valid batch slice and out_ingested pointer.
        let rc =
            unsafe { rm3d_ingest_chunks(ctx, batch1.as_ptr(), batch1.len(), &raw mut ingested) };
        assert_eq!(rc, Rm3dStatus::Ok as i32);
        assert_eq!(ingested, 1);

        // SAFETY: live ctx.
        let m1 = unsafe { rm3d_build_chunk_mesh(ctx, 0, 0, 0, 0) };
        assert!(!m1.is_null());
        assert_eq!(rm3d_live_objects(), before + 2);
        // SAFETY: live mesh handle.
        unsafe {
            assert_eq!(rm3d_mesh_vertex_count(m1), 4);
            assert_eq!(rm3d_mesh_vertex_bytes_len(m1), 4 * VERTEX_STRIDE);
            assert!(!rm3d_mesh_vertex_ptr(m1).is_null());
            assert_eq!(rm3d_mesh_index_count(m1), 6);
            assert_eq!(rm3d_mesh_index_bytes_len(m1), 24);
            assert!(!rm3d_mesh_index_ptr(m1).is_null());
        }

        // SAFETY: live ctx.
        let m2 = unsafe { rm3d_build_chunk_mesh(ctx, 0, 0, 0, 0) };
        assert!(!m2.is_null());
        let mut cache_snapshot = Rm3dCacheStats::default();
        // SAFETY: live ctx and valid stats struct.
        let stats_rc = unsafe { rm3d_cache_stats(ctx, &raw mut cache_snapshot) };
        assert_eq!(stats_rc, 0);
        assert_eq!(cache_snapshot.cached_chunks, 1);
        assert_eq!(cache_snapshot.dirty_chunks, 0);
        assert_eq!(cache_snapshot.cached_meshes, 1);
        assert_eq!(cache_snapshot.mesh_misses, 1);
        assert_eq!(cache_snapshot.mesh_hits, 1);
        assert_eq!(cache_snapshot.chunk_hits, 2);

        let batch2 = encode_chunk_batch(&[uniform_chunk(1, 0, 3, green)]);
        // SAFETY: live ctx, valid slice, null out_ingested is allowed.
        let rc2 =
            unsafe { rm3d_ingest_chunks(ctx, batch2.as_ptr(), batch2.len(), ptr::null_mut()) };
        assert_eq!(rc2, 0);
        // SAFETY: live ctx.
        let m3 = unsafe { rm3d_build_chunk_mesh(ctx, 0, 0, 0, 0) };
        assert!(!m3.is_null());
        // SAFETY: live mesh handles.
        unsafe {
            assert_eq!(rm3d_mesh_vertex_count(m1), 4);
            assert_eq!(rm3d_mesh_vertex_count(m3), 8);
            rm3d_mesh_free(m1);
            rm3d_mesh_free(m2);
            rm3d_mesh_free(m3);
        }

        let batch3 = encode_chunk_batch(&[uniform_chunk(0, 1, 4, green)]);
        // SAFETY: live ctx and slice.
        let rc3 =
            unsafe { rm3d_ingest_chunks(ctx, batch3.as_ptr(), batch3.len(), ptr::null_mut()) };
        assert_eq!(rc3, 0);
        // SAFETY: live ctx.
        let evicted_mesh = unsafe { rm3d_build_chunk_mesh(ctx, 0, 1, 0, 0) };
        assert!(evicted_mesh.is_null());
        // SAFETY: live ctx.
        let bad_dim_mesh = unsafe { rm3d_build_chunk_mesh(ctx, 9, 0, 0, 0) };
        assert!(bad_dim_mesh.is_null());
        // SAFETY: live ctx.
        let bad_lod_mesh = unsafe { rm3d_build_chunk_mesh(ctx, 0, 0, 0, 9) };
        assert!(bad_lod_mesh.is_null());

        // SAFETY: live ctx.
        let clear_rc = unsafe { rm3d_cache_clear(ctx) };
        assert_eq!(clear_rc, 0);
        // SAFETY: live ctx.
        let stats_rc2 = unsafe { rm3d_cache_stats(ctx, &raw mut cache_snapshot) };
        assert_eq!(stats_rc2, 0);
        assert_eq!(cache_snapshot, Rm3dCacheStats::default());

        // SAFETY: release context.
        unsafe { rm3d_context_free(ctx) };
        assert_eq!(rm3d_live_objects(), before);
    }

    #[test]
    fn ingest_chunks_validates_errors() {
        let _g = lock();
        let ctx = rm3d_context_new();
        // SAFETY: testing null and malformed arguments.
        unsafe {
            assert_eq!(
                rm3d_ingest_chunks(ptr::null_mut(), b"x".as_ptr(), 1, ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_ingest_chunks(ctx, ptr::null(), 0, ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
            assert_eq!(
                rm3d_ingest_chunks(ctx, b"x".as_ptr(), usize::MAX, ptr::null_mut()),
                Rm3dStatus::InvalidArgument as i32
            );
            assert_eq!(
                rm3d_ingest_chunks(ctx, b"BAD!".as_ptr(), 4, ptr::null_mut()),
                Rm3dStatus::CorruptPayload as i32
            );

            let mut unknown_dim = encode_chunk_batch(&[]);
            unknown_dim[6..10].copy_from_slice(&1u32.to_le_bytes());
            unknown_dim.extend_from_slice(&77i32.to_le_bytes());
            unknown_dim.extend_from_slice(&0i32.to_le_bytes());
            unknown_dim.extend_from_slice(&0i32.to_le_bytes());
            unknown_dim.extend_from_slice(&0u16.to_le_bytes());
            assert_eq!(
                rm3d_ingest_chunks(
                    ctx,
                    unknown_dim.as_ptr(),
                    unknown_dim.len(),
                    ptr::null_mut()
                ),
                Rm3dStatus::UnknownDimension as i32
            );

            assert_eq!(
                rm3d_cache_stats(ctx, ptr::null_mut()),
                Rm3dStatus::NullPointer as i32
            );
            rm3d_context_free(ctx);
        }
    }

    #[test]
    fn empty_bytes_handle() {
        let _g = lock();
        let h = into_bytes_handle(Vec::new());
        // SAFETY: live handle.
        unsafe {
            assert!(!rm3d_bytes_ptr(h).is_null());
            assert_eq!(rm3d_bytes_len(h), 0);
            rm3d_bytes_free(h);
        }
    }

    #[test]
    fn dimension_from_key() {
        let call = |s: &[u8]| {
            // SAFETY: slice is valid for its length.
            unsafe { rm3d_dimension_from_key(s.as_ptr(), s.len()) }
        };
        assert_eq!(call(b"minecraft:overworld"), 0);
        assert_eq!(call(b"minecraft:the_nether"), 1);
        assert_eq!(call(b"minecraft:the_end"), 2);
        assert_eq!(call(b"the_end"), 2);
        assert_eq!(call(b"mymod:moon"), DIMENSION_UNKNOWN);
        assert_eq!(call(b""), DIMENSION_UNKNOWN);
        assert_eq!(call(&[0xFF, 0xFE]), DIMENSION_INVALID_INPUT);
        // SAFETY: null pointer is explicitly handled.
        let null_key = unsafe { rm3d_dimension_from_key(ptr::null(), 3) };
        assert_eq!(null_key, DIMENSION_INVALID_INPUT);
        // SAFETY: an oversized length is rejected before the pointer is dereferenced.
        let huge = unsafe { rm3d_dimension_from_key(b"x".as_ptr(), usize::MAX) };
        assert_eq!(huge, DIMENSION_INVALID_INPUT);
    }

    #[test]
    fn guard_converts_panics() {
        assert_eq!(guard(7, || 1), 1);
        let prev = panic::take_hook();
        panic::set_hook(Box::new(|_| {}));
        let r = guard(7, || -> i32 { panic!("boom") });
        panic::set_hook(prev);
        assert_eq!(r, 7);
    }
}
