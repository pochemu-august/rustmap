# Контракт C-ABI и Java FFM (ABI v2)

> **Языки:** [English](../en/ffi-abi.md) | Русский

Документ описывает бинарный интерфейс между `map-ffi` (`rustmap3d_native`) и `FfmNativeBridge` (`ABI_VERSION = 2`).

---

## Правила безопасности и владения памятью

1. **Запрет раскрутки стека через FFI:** Все `extern "C"` функции обёрнуты в `std::panic::catch_unwind` и при панике возвращают `Rm3dStatus::Panic` (`4`) или `NULL`.
2. **Парное владение аллокациями:** Каждый объект, переданный из Rust в Java, учитывается счётчиком `LIVE_OBJECTS` и имеет парную функцию освобождения:
   - `rm3d_context_new` / `rm3d_context_new_with_capacity` ↔ `rm3d_context_free`
   - `rm3d_context_describe` ↔ `rm3d_bytes_free`
   - `rm3d_build_chunk_mesh` ↔ `rm3d_mesh_free`
   - Передача `NULL` в любую функцию `*_free` безопасна.
   - Буферы `Rm3dMesh` хранятся в `Arc<[u8]>`: попадание в кэш мешей не копирует вершины/индексы, а выданный дескриптор остаётся валидным даже после инвалидации кэша или удаления контекста.
3. **Заимствованные входные буферы:** Указатели, переданные из Java (`key`, `data`, `out`), используются только синхронно во время вызова.
4. **Потоковая привязка:** `Rm3dContext` не синхронизирован внутри; вызовы на одном контексте сериализуются вызывающей стороной.

---

## Коды возврата (`Rm3dStatus`, `i32`)

| Код | Вариант | Описание |
| ---: | :--- | :--- |
| `0` | `Ok` | Успешное выполнение |
| `1` | `NullPointer` | Обязательный указатель равен `NULL` |
| `2` | `InvalidArgument` | Некорректный аргумент (`NaN`, `±∞`, выход за диапазон) |
| `3` | `UnknownDimension` | Неизвестный идентификатор измерения (ожидается `0`, `1` или `2`) |
| `4` | `Panic` | Перехвачена внутренняя паника Rust |
| `5` | `CorruptPayload` | Нарушена структура или валидация бинарного пакета `RM3B` |

---

## Бинарный формат пачки чанков `RM3B` v1 (`rm3d_ingest_chunks`)

Все многобайтовые числа записываются в **little-endian**:

1. **Заголовок пачки (10 байт):**
   - `magic: [u8; 4]` = `"RM3B"` (`0x52, 0x4D, 0x33, 0x42`)
   - `version: u16` = `1`
   - `chunk_count: u32` (`0..=1024`)
2. **Запись чанка** (`chunk_count` раз):
   - `dimension: i32` (`0` = Overworld, `1` = Nether, `2` = End)
   - `chunk_x: i32`, `chunk_z: i32`
   - `section_count: u16` (`0..=64`)
   - **Запись секции** (`section_count` раз):
     - `section_y: i16`
     - `palette_len: u16` (`1..=4096`)
     - `palette`: `palette_len × 6` байт (`rgba: u32` LE `[R,G,B,A]`, `flags: u8` [`0x01`=видимый, `0x02`=жидкость], `emission: u8` [`0..=15`])
     - `indices` (4 096 вокселей в порядке `(y << 8) | (z << 4) | x`):
       - `palette_len == 1`: `0` байт
       - `2..=256`: `4 096` байт `u8`
       - `257..=4096`: `8 192` байта `u16` LE
     - `light_mode: u8`: `0` (`0` байт, темно) или `1` (`2 048` байт упакованных 4-битных значений света)

---

## Бинарная раскладка структур

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 байт, выравнивание 4 байта)

Смещения `0..39`: `i32` (`block_x`, `block_y`, `block_z`, `chunk_x`, `chunk_z`, `region_x`, `region_z`, `section_y`, `facing`, `dimension`). Смещения `40..47`: `u32` (`flags`, `update_count`). Смещения `48..55`: `f32` (`yaw`, `pitch`).

### `Rm3dCacheStats` (`#[repr(C)]`, 56 байт, выравнивание 8 байт)

| Смещение | Поле | Тип | Описание |
| ---: | :--- | :--- | :--- |
| `0` | `chunk_hits` | `u64` | Попадания при поиске поверхности чанка |
| `8` | `chunk_misses` | `u64` | Промахи при поиске поверхности чанка |
| `16` | `chunk_evictions` | `u64` | Вытеснения чанков по лимиту LRU |
| `24` | `mesh_hits` | `u64` | Попадания в кэш готовых мешей |
| `32` | `mesh_misses` | `u64` | Запуски построителя 3D-мешей |
| `40` | `cached_chunks` | `u32` | Текущее число чанков в кэше |
| `44` | `dirty_chunks` | `u32` | Число чанков, помеченных на перестройку меша |
| `48` | `cached_meshes` | `u32` | Число закэшированных мешей `(dim, chunk, lod)` |
| `52` | `reserved` | `u32` | Всегда `0` |

---

## Экспортируемые функции (ABI v2)

- Жизненный цикл и диагностика: `rm3d_abi_version`, `rm3d_live_objects`, `rm3d_context_new`, `rm3d_context_new_with_capacity`, `rm3d_context_free`.
- Игрок и измерения: `rm3d_dimension_from_key`, `rm3d_player_update`, `rm3d_context_describe`, `rm3d_bytes_ptr`, `rm3d_bytes_len`, `rm3d_bytes_free`.
- Кэш чанков и 3D-меши:
  - `int32_t rm3d_ingest_chunks(Rm3dContext* ctx, const uint8_t* data, size_t len, uint32_t* out_ingested)`
  - `Rm3dMesh* rm3d_build_chunk_mesh(Rm3dContext* ctx, int32_t dimension, int32_t chunk_x, int32_t chunk_z, uint8_t lod)`
  - `const uint8_t* rm3d_mesh_vertex_ptr(const Rm3dMesh* mesh)` / `size_t rm3d_mesh_vertex_bytes_len(const Rm3dMesh* mesh)` / `uint32_t rm3d_mesh_vertex_count(const Rm3dMesh* mesh)`
  - `const uint8_t* rm3d_mesh_index_ptr(const Rm3dMesh* mesh)` / `size_t rm3d_mesh_index_bytes_len(const Rm3dMesh* mesh)` / `uint32_t rm3d_mesh_index_count(const Rm3dMesh* mesh)`
  - `void rm3d_mesh_free(Rm3dMesh* mesh)`
  - `int32_t rm3d_cache_stats(const Rm3dContext* ctx, Rm3dCacheStats* out)`
  - `int32_t rm3d_cache_clear(Rm3dContext* ctx)`
