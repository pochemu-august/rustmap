# Контракт C-ABI и Java FFM

> **Языки:** [English](../en/ffi-abi.md) | Русский

Документ описывает бинарный интерфейс между `map-ffi` (`rustmap3d_native`) и `FfmNativeBridge` (`ABI_VERSION = 1`).

---

## Правила безопасности и владения памятью

1. **Запрет раскрутки стека через FFI:** Каждая функция `extern "C"` обёрнута в `std::panic::catch_unwind` и при внутренней панике возвращает `Rm3dStatus::Panic` (`4`) или `NULL`.
2. **Парное владение аллокациями:** Каждый объект, выделенный в Rust и переданный в Java, имеет парную функцию освобождения и учитывается атомарным счётчиком `LIVE_OBJECTS`:
   - `rm3d_context_new() -> *mut Rm3dContext` ↔ `rm3d_context_free(*mut Rm3dContext)`
   - `rm3d_context_describe(*const Rm3dContext) -> *mut Rm3dBytes` ↔ `rm3d_bytes_free(*mut Rm3dBytes)`
   - Передача `NULL` в любую функцию `*_free` безопасна и ничего не делает.
3. **Заимствованные входные буферы:** Указатели, переданные из Java в Rust (`key: *const u8`, `out: *mut Rm3dPlayerInfo`), читаются/записываются только во время синхронного вызова и никогда не сохраняются в Rust.
4. **Потоковая привязка:** `Rm3dContext` не синхронизирован внутри; вызывающая сторона не должна параллельно вызывать мутирующие функции на одном экземпляре `Rm3dContext*`.

---

## Бинарная раскладка структур

### `Rm3dStatus` (`i32`)

| Код | Вариант | Описание |
| ---: | :--- | :--- |
| `0` | `Ok` | Успешное выполнение |
| `1` | `NullPointer` | Обязательный указатель (`ctx` или `out`) равен `NULL` |
| `2` | `InvalidArgument` | Координата равна `NaN`/`±∞` или выходит за пределы `±30 000 000` |
| `3` | `UnknownDimension` | Неизвестный идентификатор измерения (ожидается `0`, `1` или `2`) |
| `4` | `Panic` | Перехвачена паника внутри Rust на границе FFI |

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 байт, выравнивание 4 байта)

| Смещение | Поле | Тип C / Rust | Java `ValueLayout` | Описание |
| ---: | :--- | :--- | :--- | :--- |
| `0` | `block_x` | `i32` | `JAVA_INT` | Координата блока X (`floor`) |
| `4` | `block_y` | `i32` | `JAVA_INT` | Координата блока Y (`floor`) |
| `8` | `block_z` | `i32` | `JAVA_INT` | Координата блока Z (`floor`) |
| `12` | `chunk_x` | `i32` | `JAVA_INT` | `block_x >> 4` |
| `16` | `chunk_z` | `i32` | `JAVA_INT` | `block_z >> 4` |
| `20` | `region_x` | `i32` | `JAVA_INT` | `chunk_x >> 5` |
| `24` | `region_z` | `i32` | `JAVA_INT` | `chunk_z >> 5` |
| `28` | `section_y` | `i32` | `JAVA_INT` | `block_y >> 4` |
| `32` | `facing` | `i32` | `JAVA_INT` | `0`=South, `1`=West, `2`=North, `3`=East |
| `36` | `dimension` | `i32` | `JAVA_INT` | `0`=Overworld, `1`=Nether, `2`=End |
| `40` | `flags` | `u32` | `JAVA_INT` | Бит `0` (`1`): игрок в пределах высоты строительства |
| `44` | `update_count` | `u32` | `JAVA_INT` | Счётчик успешных обновлений контекста |
| `48` | `yaw` | `f32` | `JAVA_FLOAT` | Нормализованный угол поворота `[0, 360)` |
| `52` | `pitch` | `f32` | `JAVA_FLOAT` | Ограниченный угол наклона `[-90, 90]` |

---

## Экспортируемые функции (ABI v1)

- `uint32_t rm3d_abi_version(void)` — возвращает `1`.
- `uint64_t rm3d_live_objects(void)` — возвращает число неосвобождённых FFI-объектов.
- `Rm3dContext* rm3d_context_new(void)` — создаёт контекст сессии.
- `void rm3d_context_free(Rm3dContext* ctx)` — освобождает `ctx` (безопасно для `NULL`).
- `int32_t rm3d_dimension_from_key(const uint8_t* key, size_t len)` — преобразует UTF-8 ключ измерения в `0..=2`, `-1` (`DIMENSION_UNKNOWN`) или `-2` (`DIMENSION_INVALID_INPUT`).
- `int32_t rm3d_player_update(Rm3dContext* ctx, double x, double y, double z, float yaw, float pitch, int32_t dimension, Rm3dPlayerInfo* out)` — проверяет координаты, обновляет контекст и заполняет `out` (поддерживает невыровненный `out`).
- `Rm3dBytes* rm3d_context_describe(const Rm3dContext* ctx)` — выделяет UTF-8 строку со сводкой последнего обновления (`NULL`, если обновлений ещё не было).
- `const uint8_t* rm3d_bytes_ptr(const Rm3dBytes* bytes)` / `size_t rm3d_bytes_len(const Rm3dBytes* bytes)` / `void rm3d_bytes_free(Rm3dBytes* bytes)` — чтение и освобождение буфера `Rm3dBytes`.
