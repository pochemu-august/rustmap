# Контракт C-ABI v9 и Java FFM

> **Языки:** [English](../en/ffi-abi.md) | Русский

Библиотека `rustmap_native` экспортирует плоский panic-safe C-ABI (`rm_abi_version() == 9`), подключаемый напрямую из Java 25+ через `java.lang.foreign` (`FfmNativeBridge`, маппинг библиотеки кэшируется в `Arena.global()`).

## Экспортируемые символы

- **Жизненный цикл и диагностика:** `rm_abi_version`, `rm_live_objects`, `rm_context_new`, `rm_context_free`, `rm_context_describe`, `rm_bytes_ptr`, `rm_bytes_len`, `rm_bytes_free`.
- **Мир и игрок:** `rm_dimension_from_key`, `rm_player_update`, `rm_set_world_seed`, `rm_sample_biome_name`, `rm_find_nearest_biome`.
- **2D-атлас и слои:** `rm_render_2d_map` (неблокирующий параллельный композитинг с `overlay_flags`: реальные чанки, сетка чанков 16×16 + границы регионов 512×512, слайм-чанки), `rm_ingest_chunks`, `rm_remove_chunk`, `rm_cache_stats`, `rm_cache_clear`.
- **Поиск ванильных структур:** `rm_find_structures` (16 типов структур включая 128 колец Stronghold, фильтрация по битовой маске), `rm_find_nearest_structure`.

## Владение памятью

- Каждый `RmContext*` из `rm_context_new` освобождается парным `rm_context_free`.
- Каждый `RmBytes*` из `rm_context_describe` / `rm_sample_biome_name` освобождается парным `rm_bytes_free`.
- `rm_live_objects()` отслеживает все активные FFI-аллокации и проверяется в тестах на возврат к 0.
