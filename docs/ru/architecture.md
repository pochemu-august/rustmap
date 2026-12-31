# Архитектура RustMap

> **Языки:** [English](../en/architecture.md) | **Русский**

## Общая схема системы

RustMap строго разделяет UI и жизненный цикл клиента (Java 25+ / Fabric / Minecraft 26.4.1) и тяжёлую процедурную математику, кэширование и пиксельный композитинг (нативная `cdylib` на Rust через `java.lang.foreign` C-ABI v11):

1. **Клиент Java / Fabric (`minecraft-mod/`):**
   - **`RustMapClient` и `RustMapConfig`:** управляют жизненным циклом, автоматически считывают сид одиночного мира из `IntegratedServer`, отслеживают смерти игрока и сохраняют настройки в `config/rustmap.properties` (доступны из панели карты и через **Mod Menu**).
   - **`LoadedChunkExtractor` и `WorldMapDiskStorage`:** извлекают не более 256 видимых колонок поверхности на чанк (пропуская потолок из бедрока в Незере `y <= 122`, игнорируя декоративную растительность и дожидаясь 4 соседних чанков для бесшовного 5×5 смешивания биомов). Пакеты кодируются в бинарный формат `RM3B` и асинхронно сохраняются в сжатые файлы регионов 32×32 `.rmr` в `<gameDir>/rustmap/worlds/<worldId>/`.
   - **`WorldMapScreen` и `Map2dCamera`:** обеспечивают плавное панорамирование и зум (`0.25..96` бл/пикс) по всему миру `[-30 000 000, +30 000 000]`, боковую панель с 3 вкладками (`Структуры`, `Биомы`, `Метки`), quart-кэширование биома под курсором, переход по `X, Z`, пересчёт координат Незер ↔ Верхний мир (`÷8 / ×8`) и неблокирующий вывод иконок структур.
   - **`Map2dRenderer`:** передаёт `NativeImage.getPixelBytes()` напрямую через FFM в Rust, поверх рисует сглаженную SDF-векторную стрелку игрока постоянного экранного размера и отправляет кадр на GPU через `NativeImage.writeToGpuTexture` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` (100% совместимо с Vulkan и OpenGL). Dirty-check исключает лишние перезаливки на статичной карте.

2. **Нативное ядро на Rust (`rust-core/`, `unsafe_code = "deny"` вне `map-ffi`):**
   - **`map-core`:** мировые координаты (`±30 000 000`), измерения, бинарный кодек `RM3B` v1 со строгими лимитами входных пакетов, извлечение поверхности и `O(1)` LRU-кэш `WorldCache` (`HashMap` + ленивая очередь `VecDeque`), хранящий компактные срезы `SurfaceChunk` (`2 КБ/чанк` — ~32 МБ на 16 000 чанков).
   - **`map-gen`:**
     - **Генерация MC 26.4.1:** `Xoroshiro128++` (MD5 `RandomSupport`), `LegacyRandomSource`, `NormalNoise` / `PerlinNoise` / `SimplexNoise`, 3D кубические сплайны рельефа Эрмита (`splines.rs`), 3D/6D `ClimateRTree` на 66 биомов (включая `sulfur_caves` и `ice_caves` из 26.4.1) и `TheEndBiomeSource`.
     - **Порт `cubiomes` на Safe Rust (`cubiomes_ext.rs` и `structures.rs`):** все 26 типов структур и фич (включая `AbandonedCamp` из 26.4.1), расчёт поворотов Jigsaw, рекурсивный солвер кораблей Городов Энда (`EndCityPieces`), 128 колец Stronghold и оценка точки спавна по сиду.
     - **Два неблокирующих фоновых воркера и процедурный рельеф сверху (`terrain.rs`):** `TileCache` (`rustmap-tile-worker`, LRU на 2048 тайлов с поддержкой `TileStyle::Terrain` и `TileStyle::Biome`, прогрессивная LOD-пирамида, билинейная фильтрация родительских тайлов, кроссфейд 220 мс, безделениевый `TileRowCursor`) и `StructureCache` (`rustmap-struct-worker` + `rustmap-strongholds`, двухпоколенный кэш `RegionStore` на 131 тыс. регионов, чтение за `< 0.05 мс`).
   - **`map-ffi`:** panic-safe (`catch_unwind`) мост C-ABI v12 (`rm_*`) с построчно-кэшированным `rayon`-композитингом, плавным 240 мс замещением предикта реальными чанками (`recent_chunks`) и атомарным счётчиком `LIVE_OBJECTS` для контроля отсутствия утечек памяти.
