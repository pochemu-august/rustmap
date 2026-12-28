# C-ABI v8 & Java FFM Contract

> **Languages:** English | [Русский](../ru/ffi-abi.md)

`rustmap_native` exports a flat, panic-safe C-ABI (`rm_abi_version() == 8`) consumed directly via Java 25+ `java.lang.foreign` (`FfmNativeBridge`, library cached in `Arena.global()`).

## Exported Symbols

- **Lifecycle & Diagnostics:** `rm_abi_version`, `rm_live_objects`, `rm_context_new`, `rm_context_free`, `rm_context_describe`, `rm_bytes_ptr`, `rm_bytes_len`, `rm_bytes_free`.
- **World & Player:** `rm_dimension_from_key`, `rm_player_update`, `rm_set_world_seed`, `rm_sample_biome_name`.
- **2D Atlas & Explored Chunks:** `rm_render_2d_map` (non-blocking, parallel compositing with async worker + parent-tile fallback), `rm_ingest_chunks`, `rm_remove_chunk`, `rm_cache_stats`, `rm_cache_clear`.
- **Vanilla Structure Locator:** `rm_find_structures` (bitmask-filtered, center-out fair quota across viewport), `rm_find_nearest_structure` (expanding radius search for structure jump).

## Memory Ownership

- Every `RmContext*` from `rm_context_new` is paired with `rm_context_free`.
- Every `RmBytes*` from `rm_context_describe` / `rm_sample_biome_name` is paired with `rm_bytes_free`.
- `rm_live_objects()` tracks all live FFI allocations and is asserted to return to baseline in tests.
