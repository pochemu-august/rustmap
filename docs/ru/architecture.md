# Обзор архитектуры

> **Языки:** [English](../en/architecture.md) | Русский

## Цели проектирования

1. **Отсутствие фризов клиента:** Декодирование чанков, математика предгенерации по сиду и построение 3D-мешей выполняются вне кучи JVM в нативном ядре на Rust, не создавая нагрузки на сборщик мусора (GC) и не блокируя поток рендера Minecraft.
2. **Строгая безопасность памяти на границе FFI:** Во всех крейтах workspace запрещён `unsafe` (`unsafe_code = "deny"`), кроме изолированного слоя `map-ffi`, где каждый блок `unsafe` задокументирован, проверен под **Miri** и защищён парными функциями освобождения.
3. **Разделение байткода Java 21 и Java 22+:** Minecraft 1.21.4 использует Java 21 как базовую версию, где FFM API находился в статусе preview (требуя `--enable-preview` строго на JDK 21), тогда как в Java 22 FFM API стал финальным стандартом (JEP 454).

---

## Двухуровневая схема компиляции (`main` и `ffm`)

```mermaid
flowchart LR
    MC["Клиент Minecraft 1.21.4\n(байткод Java 21)"] --> Client["RustMap3dClient\n(src/main, --release 21)"]
    Client --> Loader["NativeLibraryLoader\nRuntime.version().feature() >= 22?"]
    Loader -- "Java 21" --> Fallback["Безопасная деградация\nЛог + сообщение в чате"]
    Loader -- "Java 22+" --> FFM["FfmNativeBridge\n(src/ffm, --release 22)"]
    FFM -- "java.lang.foreign\nDowncall MethodHandles" --> FFI["rustmap3d_native\n(map-ffi C-ABI)"]
    FFI --> Core["map-core / map-gen / map-mesh"]
```

- `src/main` компилируется с `--release 21` и содержит `RustMap3dClient`, интерфейс `NativeBridge`, `PlayerInfo` и `NativeLibraryLoader`. В этом слое нет ни одного импорта из `java.lang.foreign`, поэтому Fabric Loader и Mixin корректно загружают мод на любой JVM 21+.
- `src/ffm` компилируется с `--release 22` и реализует `NativeBridge` через финальный пакет `java.lang.foreign` (`Arena`, `Linker`, `SymbolLookup`, `MemorySegment`). `NativeLibraryLoader` загружает `FfmNativeBridge` через рефлексию только после проверки `Runtime.version().feature() >= 22`.

---

## Крейты Rust Workspace (`rust-core/`)

| Крейт | Ответственность (Фаза 0) | Развитие в следующих фазах |
| :--- | :--- | :--- |
| `map-core` | Конвертация мировых координат → блок → чанк → регион (с `floor` и валидацией `±30 000 000`), измерения и их высотные границы, нормализация углов, стороны света и `PlayerState::summarize`. | Снимки высот и палитр чанков, кэш мешей, динамические Y-срезы для Незера (Фазы 1–3). |
| `map-gen` | `WorldSeed::parse` с точным воспроизведением `Long.parseLong` / UTF-16 `String.hashCode()` из Java, биективный миксер `splitmix64` и детерминированный `chunk_seed(seed, chunk_pos)`. | Многопоточная (`rayon`) предгенерация 3D-рельефа и окраски биомов с контролем CPU/RAM (Фаза 4). |
| `map-mesh` | `#[repr(C)]` вершина `Vertex` (28 байт: `position: [f32; 3]`, `normal: [f32; 3]`, `color: RGBA8`), zero-copy байтовые срезы через `bytemuck` и буфер индексов `MeshBuffer`. | Построение 3D-мешей поверхности, затенение, атрибуты ночного света блоков и уровни LOD (Фазы 1–3). |
| `map-ffi` | Тонкая C-ABI обёртка (`cdylib` + `rlib`), перехват паник `catch_unwind`, атомарный счётчик живых объектов и обновление состояния игрока (`rm3d_player_update`, `rm3d_context_describe`). | Приём чанков из игры и передача нативных буферов мешей для загрузки в OpenGL (Фазы 1–2). |
