# C-ABI & Java FFM Contract (ABI v3)

> **Languages:** English | [Русский](../ru/ffi-abi.md)

This document defines the binary contract between `map-ffi` (`rustmap3d_native`) and `FfmNativeBridge` (`ABI_VERSION = 3`).

---

## Safety & Ownership Rules

1. **No unwinding across FFI:** Every `extern "C"` entry point wraps its body in `std::panic::catch_unwind`, returning `Rm3dStatus::Panic` (`4`) or `NULL` on internal panic.
2. **Paired heap ownership (`LIVE_OBJECTS` tracked):**
   - `rm3d_context_new` / `rm3d_context_new_with_capacity` ↔ `rm3d_context_free`
   - `rm3d_context_describe` ↔ `rm3d_bytes_free`
   - `rm3d_build_chunk_mesh` / `rm3d_build_player_marker` ↔ `rm3d_mesh_free`
   - Raw pointers returned by `rm3d_mesh_vertex_ptr` and `rm3d_mesh_index_ptr` remain valid until `rm3d_mesh_free(mesh)`, enabling direct zero-copy `nglBufferData` uploads.
3. **Borrowed inputs:** Buffers passed from Java (`key`, `data`, `out_buf`, `out`) are accessed synchronously during the call and never retained.

---

## Struct Layouts

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 bytes, alignment 4)
Offsets `0..39`: `i32` (`block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`). Offsets `40..47`: `u32` (`flags`, `update_count`). Offsets `48..55`: `f32` (`yaw`, `pitch`).

### `Rm3dCacheStats` (`#[repr(C)]`, 56 bytes, alignment 8)
Offsets `0..39`: `u64` (`chunk_hits`, `chunk_misses`, `chunk_evictions`, `mesh_hits`, `mesh_misses`). Offsets `40..55`: `u32` (`cached_chunks`, `dirty_chunks`, `cached_meshes`, `reserved`).

### `Rm3dChunkMeta` (`#[repr(C)]`, 16 bytes, alignment 8)

| Byte Offset | Field | Type | Description |
| ---: | :--- | :--- | :--- |
| `0` | `mesh_epoch` | `u64` | Monotonic epoch bumped on self or 4-neighbour change |
| `8` | `chunk_x` | `i32` | Chunk column X |
| `12` | `chunk_z` | `i32` | Chunk column Z |

---

## Exported Symbols (ABI v3)

- Lifecycle & diagnostics: `rm3d_abi_version` (`3`), `rm3d_live_objects`, `rm3d_context_new`, `rm3d_context_new_with_capacity`, `rm3d_context_free`.
- Player & dimensions: `rm3d_dimension_from_key`, `rm3d_player_update`, `rm3d_context_describe`, `rm3d_bytes_ptr`, `rm3d_bytes_len`, `rm3d_bytes_free`.
- Chunk cache & VRAM residency:
  - `int32_t rm3d_ingest_chunks(Rm3dContext* ctx, const uint8_t* data, size_t len, uint32_t* out_ingested)` (wire format `RM3B` v1)
  - `int32_t rm3d_remove_chunk(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z)`
  - `uint32_t rm3d_resident_chunk_count(const Rm3dContext* ctx, int32_t dimension)`
  - `int32_t rm3d_copy_resident_chunks(const Rm3dContext* ctx, int32_t dimension, Rm3dChunkMeta* out_buf, uint32_t cap, uint32_t* out_written)`
  - `int32_t rm3d_cache_stats(const Rm3dContext* ctx, Rm3dCacheStats* out)`
  - `int32_t rm3d_cache_clear(Rm3dContext* ctx)`
- 3D meshes & player marker:
  - `Rm3dMesh* rm3d_build_chunk_mesh(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z, uint8_t lod)`
  - `Rm3dMesh* rm3d_build_player_marker(void)`
  - `rm3d_mesh_vertex_ptr`, `rm3d_mesh_vertex_bytes_len`, `rm3d_mesh_vertex_count`, `rm3d_mesh_index_ptr`, `rm3d_mesh_index_bytes_len`, `rm3d_mesh_index_count`, `rm3d_mesh_free`.
