# C-ABI v12 & Java FFM Contract

> **Languages:** **English** | [Русский](../ru/ffi-abi.md)

`rustmap_native` (`rust-core/map-ffi`) exports a flat, panic-safe (`catch_unwind`) C-ABI (`rm_abi_version() == 12`) consumed directly by Java 25+ `java.lang.foreign` (`FfmNativeBridge`) without JNI or `--enable-native-access=ALL-UNNAMED`.

## Struct Layouts (`#[repr(C)]`)

- **`RmPlayerInfo` (`56` bytes, 4-byte aligned):** `block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`, `flags`, `update_count`, `yaw`, `pitch`.
- **`RmStructurePin` (`12` bytes, 4-byte aligned):** `block_x: i32`, `block_z: i32`, `kind: u32` — packs `(start_y_u16 << 16) | (variant_flags_u8 << 8) | kind_u8`.
- **`RmCacheStats` (`48` bytes, 8-byte aligned):** `cached_chunks: u32`, `cached_tiles: u32`, `tile_hits: u64`, `tile_misses: u64`, `tile_evictions: u64`, `chunk_evictions: u64`, `pending_tiles: u32`, `pending_structures: u32`.

## Exported Symbols

- **Lifecycle & Leak Diagnostics:** `rm_abi_version`, `rm_live_objects`, `rm_context_new`, `rm_context_free`, `rm_context_describe`, `rm_bytes_ptr`, `rm_bytes_len`, `rm_bytes_free`.
- **World, Seed, Biomes & Spawn:** `rm_dimension_from_key`, `rm_player_update`, `rm_set_world_seed`, `rm_sample_biome_name`, `rm_find_nearest_biome`, `rm_estimate_spawn`.
- **2D Atlas & Overlays:** `rm_render_2d_map` (non-blocking scanline-cached `rayon` compositor with coarse-first LOD pyramid and 240 ms real-chunk dissolve; supports `RM_OVERLAY_REAL_CHUNKS`, `RM_OVERLAY_CHUNK_GRID`, `RM_OVERLAY_SLIME_CHUNKS`, `RM_OVERLAY_TERRAIN_VIEW`), `rm_ingest_chunks`, `rm_remove_chunk`, `rm_cache_stats`, `rm_cache_clear`.
- **26-Kind Structure Finder:** `rm_find_structures` (zero-stall async viewport reader backed by `rustmap-struct-worker` & `rustmap-strongholds`), `rm_find_nearest_structure` (expanding ring + per-chunk spiral search).

## Memory Ownership & Safety Invariants

- Every non-null `RmContext*` returned by `rm_context_new` is paired with `rm_context_free` (which joins all background worker threads deterministically before dropping caches).
- Every non-null `RmBytes*` returned by `rm_context_describe` or `rm_sample_biome_name` is paired with `rm_bytes_free` inside a `try / finally` block in `FfmNativeBridge.readAndFreeBytes`.
- `rm_live_objects()` tracks every live heap handle across the FFI boundary and is asserted to return to `0` / baseline in both Rust (`ffi_leaks.rs`) and Java (`FfmNativeBridgeTest`).
