# Архитектура RustMap

> **Языки:** [English](../en/architecture.md) | Русский

## Общая схема

RustMap разделяет обязанности по границе C-ABI v6 (`rustmap_native`):

1. **Клиент Java / Fabric (`minecraft-mod/`):**
   - `RustMapClient` управляет жизненным циклом, автоматически читает сид одиночного мира через `IntegratedServer` и передаёт загруженные чанки в `LoadedChunkExtractor` (отфильтровывая декоративные неполные блоки).
   - `WorldMapScreen` + `Map2dCamera` обеспечивают плавную навигацию и зум до `±30 000 000`, переключение слоя реальных чанков, ручной ввод сида и отображение биома под курсором.
   - `Map2dRenderer` пишет напрямую в `NativeImage.getPixelBytes()`, рисует сглаженную векторную стрелку игрока и заливает текстуру через `NativeImage.writeToGpuTexture` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` (нативно на Vulkan и OpenGL). Dirty-check пропускает лишние перезаливки на статичной карте.
2. **Нативное ядро Rust (`rust-core/`):**
   - `map-core` — координаты, измерения, компактный бинарный кодек `RM3B`, извлечение поверхности и LRU-кэш `WorldCache`.
   - `map-gen` — точные `Xoroshiro128++` / `LegacyRandomSource`, `NormalNoise` / `PerlinNoise` / `SimplexNoise`, 6D `ClimateRTree` (62 ванильных биома MC 26.4.1), палитра в стиле Chunkbase и неблокирующий асинхронный `TileCache` с фоновым потоком `rayon`, quart-дедупликацией и fallback из родительских тайлов.
   - `map-ffi` — panic-safe C-ABI v6 мост (`rm_*`), предоставляющий zero-copy рендер RGBA8, приём чанков и сэмплинг биомов.
