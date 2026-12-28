# RustMap Architecture

> **Languages:** English | [Русский](../ru/architecture.md)

## High-Level Design

RustMap splits responsibilities strictly along a zero-copy C-ABI v6 boundary (`rustmap_native`):

1. **Java / Fabric Client (`minecraft-mod/`):**
   - `RustMapClient` manages lifecycle, detects singleplayer world seeds via `IntegratedServer`, and feeds loaded chunks into `LoadedChunkExtractor` (filtering out non-full decorative blocks).
   - `WorldMapScreen` + `Map2dCamera` provide smooth panning and zooming across `±30,000,000` blocks, real-chunk overlay toggling, manual seed entry, and cursor biome readouts.
   - `Map2dRenderer` writes directly into `NativeImage.getPixelBytes()`, rasterizes the anti-aliased vector player chevron, and uploads via `NativeImage.writeToGpuTexture` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` (natively compatible with both Vulkan and OpenGL). A frame dirty-check skips redundant uploads when static.
2. **Rust Native Core (`rust-core/`):**
   - `map-core` — coordinates, dimensions, compact `RM3B` binary chunk batch codec, surface extraction, and bounded LRU `WorldCache`.
   - `map-gen` — exact Minecraft 26.4.1 `Xoroshiro128++` / `LegacyRandomSource`, `NormalNoise` / `PerlinNoise` / `SimplexNoise`, 6D `ClimateRTree` (62 vanilla biomes), Chunkbase-style palette, and non-blocking async `TileCache` backed by a `rayon` worker thread with quart deduplication and parent-tile fallback.
   - `map-ffi` — panic-safe C-ABI v6 bridge (`rm_*` symbols) exposing zero-copy RGBA8 2D rendering, chunk ingestion, and biome sampling.
