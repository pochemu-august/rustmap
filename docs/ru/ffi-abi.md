# Контракт C-ABI и Java FFM (ABI v3)

> **Языки:** [English](../en/ffi-abi.md) | Русский

Документ описывает бинарный интерфейс между `map-ffi` (`rustmap3d_native`) и `FfmNativeBridge` (`ABI_VERSION = 3`).

---

## Правила безопасности и владения памятью

1. **Запрет раскрутки стека через FFI:** Все функции `extern "C"` обёрнуты в `std::panic::catch_unwind` и при панике возвращают `Rm3dStatus::Panic` (`4`) или `NULL`.
2. **Парное владение аллокациями (учёт в `LIVE_OBJECTS`):**
   - `rm3d_context_new` / `rm3d_context_new_with_capacity` ↔ `rm3d_context_free`
   - `rm3d_context_describe` ↔ `rm3d_bytes_free`
   - `rm3d_build_chunk_mesh` / `rm3d_build_player_marker` ↔ `rm3d_mesh_free`
   - Указатели `rm3d_mesh_vertex_ptr` и `rm3d_mesh_index_ptr` валидны до вызова `rm3d_mesh_free(mesh)`, обеспечивая прямую zero-copy передачу в `nglBufferData`.
3. **Заимствованные входные буферы:** Буферы, переданные из Java (`key`, `data`, `out_buf`, `out`), используются строго синхронно во время вызова.

---

## Бинарная раскладка структур

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 байт, выравнивание 4 байта)
Смещения `0..39`: `i32` (`block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`). Смещения `40..47`: `u32` (`flags`, `update_count`). Смещения `48..55`: `f32` (`yaw`, `pitch`).

### `Rm3dCacheStats` (`#[repr(C)]`, 56 байт, выравнивание 8 байт)
Смещения `0..39`: `u64` (`chunk_hits`, `chunk_misses`, `chunk_evictions`, `mesh_hits`, `mesh_misses`). Смещения `40..55`: `u32` (`cached_chunks`, `dirty_chunks`, `cached_meshes`, `reserved`).

### `Rm3dChunkMeta` (`#[repr(C)]`, 16 байт, выравнивание 8 байт)

| Смещение | Поле | Тип | Описание |
| ---: | :--- | :--- | :--- |
| `0` | `mesh_epoch` | `u64` | Монотонная эпоха меша (растёт при изменении чанка или 4 соседей) |
| `8` | `chunk_x` | `i32` | Координата чанка X |
| `12` | `chunk_z` | `i32` | Координата чанка Z |

---

## Экспортируемые функции (ABI v3)

- Жизненный цикл и диагностика: `rm3d_abi_version` (`3`), `rm3d_live_objects`, `rm3d_context_new`, `rm3d_context_new_with_capacity`, `rm3d_context_free`.
- Игрок и измерения: `rm3d_dimension_from_key`, `rm3d_player_update`, `rm3d_context_describe`, `rm3d_bytes_ptr`, `rm3d_bytes_len`, `rm3d_bytes_free`.
- Кэш чанков и синхронизация VRAM:
  - `int32_t rm3d_ingest_chunks(Rm3dContext* ctx, const uint8_t* data, size_t len, uint32_t* out_ingested)` (протокол `RM3B` v1)
  - `int32_t rm3d_remove_chunk(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z)`
  - `uint32_t rm3d_resident_chunk_count(const Rm3dContext* ctx, int32_t dimension)`
  - `int32_t rm3d_copy_resident_chunks(const Rm3dContext* ctx, int32_t dimension, Rm3dChunkMeta* out_buf, uint32_t cap, uint32_t* out_written)`
  - `int32_t rm3d_cache_stats(const Rm3dContext* ctx, Rm3dCacheStats* out)`
  - `int32_t rm3d_cache_clear(Rm3dContext* ctx)`
- 3D-меши рельефа и маркер игрока:
  - `Rm3dMesh* rm3d_build_chunk_mesh(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z, uint8_t lod)`
  - `Rm3dMesh* rm3d_build_player_marker(void)`
  - `rm3d_mesh_vertex_ptr`, `rm3d_mesh_vertex_bytes_len`, `rm3d_mesh_vertex_count`, `rm3d_mesh_index_ptr`, `rm3d_mesh_index_bytes_len`, `rm3d_mesh_index_count`, `rm3d_mesh_free`.
