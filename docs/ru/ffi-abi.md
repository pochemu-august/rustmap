# Контракт C-ABI v12 и Java FFM

> **Языки:** [English](../en/ffi-abi.md) | **Русский**

Библиотека `rustmap_native` (`rust-core/map-ffi`) экспортирует плоский panic-safe (`catch_unwind`) C-ABI (`rm_abi_version() == 12`), вызываемый напрямую из Java 25+ через `java.lang.foreign` (`FfmNativeBridge`) без JNI и без флага `--enable-native-access=ALL-UNNAMED`.

## Бинарная раскладка структур (`#[repr(C)]`)

- **`RmPlayerInfo` (`56` байт, выравнивание 4 байта):** `block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`, `flags`, `update_count`, `yaw`, `pitch`.
- **`RmStructurePin` (`12` байт, выравнивание 4 байта):** `block_x: i32`, `block_z: i32`, `kind: u32` — упаковывает `(start_y_u16 << 16) | (variant_flags_u8 << 8) | kind_u8`.
- **`RmCacheStats` (`48` байт, выравнивание 8 байт):** `cached_chunks: u32`, `cached_tiles: u32`, `tile_hits: u64`, `tile_misses: u64`, `tile_evictions: u64`, `chunk_evictions: u64`, `pending_tiles: u32`, `pending_structures: u32`.

## Экспортируемые функции

- **Жизненный цикл и контроль утечек:** `rm_abi_version`, `rm_live_objects`, `rm_context_new`, `rm_context_free`, `rm_context_describe`, `rm_bytes_ptr`, `rm_bytes_len`, `rm_bytes_free`.
- **Мир, сид, биомы и спавн:** `rm_dimension_from_key`, `rm_player_update`, `rm_set_world_seed`, `rm_sample_biome_name`, `rm_find_nearest_biome`, `rm_estimate_spawn`.
- **2D-атлас и слои:** `rm_render_2d_map` (неблокирующий построчно-кэшированный `rayon`-композитор с прогрессивной LOD-пирамидой и плавным 240 мс замещением реальными чанками; флаги `RM_OVERLAY_REAL_CHUNKS`, `RM_OVERLAY_CHUNK_GRID`, `RM_OVERLAY_SLIME_CHUNKS`, `RM_OVERLAY_TERRAIN_VIEW`), `rm_ingest_chunks`, `rm_remove_chunk`, `rm_cache_stats`, `rm_cache_clear`.
- **Поиск 26 типов структур:** `rm_find_structures` (мгновенное асинхронное чтение видимой области с фоновым дорасчётом в `rustmap-struct-worker` и `rustmap-strongholds`), `rm_find_nearest_structure` (поиск расширяющимися кольцами и спиралью чанков).

## Владение памятью и инварианты безопасности

- Каждый ненулевой `RmContext*` из `rm_context_new` освобождается парным вызовом `rm_context_free` (детерминированно завершающим все фоновые потоки перед очисткой памяти).
- Каждый ненулевой `RmBytes*` из `rm_context_describe` или `rm_sample_biome_name` гарантированно освобождается через `rm_bytes_free` в блоке `try / finally` внутри `FfmNativeBridge.readAndFreeBytes`.
- Счётчик `rm_live_objects()` отслеживает все живые FFI-объекты и проверяется на отсутствие утечек в тестах Rust (`ffi_leaks.rs`) и Java (`FfmNativeBridgeTest`).
