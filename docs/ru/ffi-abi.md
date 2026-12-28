# Контракт C-ABI v8 и Java FFM

> **Языки:** [English](../en/ffi-abi.md) | Русский

Библиотека `rustmap_native` экспортирует плоский panic-safe C-ABI (`rm_abi_version() == 8`), подключаемый напрямую из Java 25+ через `java.lang.foreign` (`FfmNativeBridge`, маппинг библиотеки кэшируется в `Arena.global()`).

## Экспортируемые символы

- **Жизненный цикл и диагностика:** `rm_abi_version`, `rm_live_objects`, `rm_context_new`, `rm_context_free`, `rm_context_describe`, `rm_bytes_ptr`, `rm_bytes_len`, `rm_bytes_free`.
- **Мир и игрок:** `rm_dimension_from_key`, `rm_player_update`, `rm_set_world_seed`, `rm_sample_biome_name`.
- **2D-атлас и реальные чанки:** `rm_render_2d_map` (неблокирующий параллельный композитинг с фоновым воркером и fallback родительских тайлов), `rm_ingest_chunks`, `rm_remove_chunk`, `rm_cache_stats`, `rm_cache_clear`.
- **Поиск ванильных структур:** `rm_find_structures` (фильтрация по битовой маске, равномерная квота и сортировка от центра к краям), `rm_find_nearest_structure` (поиск ближайшей структуры с расширяющимся радиусом).

## Владение памятью

- Каждый `RmContext*` из `rm_context_new` освобождается парным `rm_context_free`.
- Каждый `RmBytes*` из `rm_context_describe` / `rm_sample_biome_name` освобождается парным `rm_bytes_free`.
- `rm_live_objects()` отслеживает все активные FFI-аллокации и проверяется в тестах на возврат к 0.
