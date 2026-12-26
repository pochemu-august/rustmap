# C-ABI & Java FFM Contract (ABI v2)

> **Languages:** English | [Русский](../ru/ffi-abi.md)

This document defines the binary contract between `map-ffi` (`rustmap3d_native`) and `FfmNativeBridge` (`ABI_VERSION = 2`).

---

## Safety & Ownership Rules

1. **No unwinding across FFI:** Every `extern "C"` entry point wraps its body in `std::panic::catch_unwind`, returning `Rm3dStatus::Panic` (`4`) or `NULL` if an internal panic occurs.
2. **Paired heap ownership:** Every pointer allocated by Rust and returned to Java has a dedicated release function and is tracked by `LIVE_OBJECTS`:
   - `rm3d_context_new` / `rm3d_context_new_with_capacity` ↔ `rm3d_context_free`
   - `rm3d_context_describe` ↔ `rm3d_bytes_free`
   - `rm3d_build_chunk_mesh` ↔ `rm3d_mesh_free`
   - Passing `NULL` to any `*_free` function is a safe no-op.
   - `Rm3dMesh` buffers are backed by `Arc<[u8]>`, so cached mesh sharing is zero-copy and handles remain valid even if the cache entry is invalidated or the context is freed first.
3. **Borrowed inputs:** Pointers passed from Java to Rust (`key`, `data`, `out`) are read/written synchronously during the call and never retained.
4. **Thread confinement:** `Rm3dContext` is single-owner and not synchronized internally.

---

## Status Codes (`Rm3dStatus`, `i32`)

| Value | Variant | Meaning |
| ---: | :--- | :--- |
| `0` | `Ok` | Call succeeded |
| `1` | `NullPointer` | A required pointer argument was `NULL` |
| `2` | `InvalidArgument` | Coordinate/length was `NaN`, `±∞`, or out of range |
| `3` | `UnknownDimension` | Dimension id is not `0` (Overworld), `1` (Nether), or `2` (End) |
| `4` | `Panic` | Internal Rust panic caught at FFI boundary |
| `5` | `CorruptPayload` | `RM3B` chunk batch buffer failed framing or section validation |

---

## Binary Wire Format: `RM3B` v1 (`rm3d_ingest_chunks`)

All multi-byte integers are **little-endian**:

1. **Batch Header (10 bytes):**
   - `magic: [u8; 4]` = `"RM3B"` (`0x52, 0x4D, 0x33, 0x42`)
   - `version: u16` = `1`
   - `chunk_count: u32` (`0..=1024`)
2. **Chunk Entry** (repeated `chunk_count` times):
   - `dimension: i32` (`0` = Overworld, `1` = Nether, `2` = End)
   - `chunk_x: i32`, `chunk_z: i32`
   - `section_count: u16` (`0..=64`)
   - **Section Entry** (repeated `section_count` times):
     - `section_y: i16`
     - `palette_len: u16` (`1..=4096`)
     - `palette`: `palette_len × 6` bytes (`rgba: u32` LE `[R,G,B,A]`, `flags: u8` [`0x01`=visible, `0x02`=fluid], `emission: u8` [`0..=15`])
     - `indices` (4,096 voxels in `(y << 8) | (z << 4) | x` order):
       - `palette_len == 1`: `0` bytes
       - `2..=256`: `4,096` `u8` bytes
       - `257..=4096`: `8,192` `u16` LE bytes
     - `light_mode: u8`: `0` (`0` bytes, all dark) or `1` (`2,048` packed 4-bit nibble bytes)

---

## Struct Layouts

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 bytes, alignment 4)

Offsets `0..39`: `i32` (`block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`). Offsets `40..47`: `u32` (`flags`, `update_count`). Offsets `48..55`: `f32` (`yaw`, `pitch`).

### `Rm3dCacheStats` (`#[repr(C)]`, 56 bytes, alignment 8)

| Byte Offset | Field | Type | Description |
| ---: | :--- | :--- | :--- |
| `0` | `chunk_hits` | `u64` | Successful chunk surface lookups |
| `8` | `chunk_misses` | `u64` | Failed chunk surface lookups |
| `16` | `chunk_evictions` | `u64` | Chunks evicted by LRU cap |
| `24` | `mesh_hits` | `u64` | Cached mesh hits |
| `32` | `mesh_misses` | `u64` | Mesher executions |
| `40` | `cached_chunks` | `u32` | Current chunks in cache |
| `44` | `dirty_chunks` | `u32` | Chunks pending mesh rebuild |
| `48` | `cached_meshes` | `u32` | Cached `(dim, chunk, lod)` meshes |
| `52` | `reserved` | `u32` | Always `0` |

---

## Exported Symbols (ABI v2)

- Lifecycle & diagnostics: `rm3d_abi_version`, `rm3d_live_objects`, `rm3d_context_new`, `rm3d_context_new_with_capacity`, `rm3d_context_free`.
- Player & dimensions: `rm3d_dimension_from_key`, `rm3d_player_update`, `rm3d_context_describe`, `rm3d_bytes_ptr`, `rm3d_bytes_len`, `rm3d_bytes_free`.
- Chunk cache & 3D meshing:
  - `int32_t rm3d_ingest_chunks(Rm3dContext* ctx, const uint8_t* data, size_t len, uint32_t* out_ingested)`
  - `Rm3dMesh* rm3d_build_chunk_mesh(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z, uint8_t lod)`
  - `const uint8_t* rm3d_mesh_vertex_ptr(const Rm3dMesh* mesh)` / `size_t rm3d_mesh_vertex_bytes_len(const Rm3dMesh* mesh)` / `uint32_t rm3d_mesh_vertex_count(const Rm3dMesh* mesh)`
  - `const uint8_t* rm3d_mesh_index_ptr(const Rm3dMesh* mesh)` / `size_t rm3d_mesh_index_bytes_len(const Rm3dMesh* mesh)` / `uint32_t rm3d_mesh_index_count(const Rm3dMesh* mesh)`
  - `void rm3d_mesh_free(Rm3dMesh* mesh)`
  - `int32_t rm3d_cache_stats(const Rm3dContext* ctx, Rm3dCacheStats* out)`
  - `int32_t rm3d_cache_clear(Rm3dContext* ctx)`
