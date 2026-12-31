# RustMap Architecture

> **Languages:** **English** | [Русский](../ru/architecture.md)

## System Overview

RustMap separates UI/rendering lifecycle (Java 25+ / Fabric / Minecraft 26.4.1) from heavy procedural mathematics, caching, and pixel compositing (native Rust `cdylib` via `java.lang.foreign` C-ABI v11):

1. **Java / Fabric Client (`minecraft-mod/`):**
   - **`RustMapClient` & `RustMapConfig`:** Manages client lifecycle, automatically reads the singleplayer world seed from `IntegratedServer`, tracks player death points, and persists settings in `config/rustmap.properties` (accessible in-map and via **Mod Menu**).
   - **`LoadedChunkExtractor` & `WorldMapDiskStorage`:** Extracts at most 256 visible surface columns per loaded chunk (slicing below the Nether bedrock roof `y <= 122`, skipping decorative non-full blocks, and waiting for 4 orthogonal neighbors so Minecraft's 5×5 biome blend has zero seam lines). Batches chunks in `RM3B` binary format and persists compressed 32×32 `.rmr` region files asynchronously under `<gameDir>/rustmap/worlds/<worldId>/`.
   - **`WorldMapScreen` & `Map2dCamera`:** Provides exponential zoom (`0.25..96` b/px) and panning across `[-30,000,000, +30,000,000]`, a 3-tab side drawer (`Structures`, `Biomes`, `Waypoints`), quart-cached cursor biome lookup, `X, Z` jump, Nether ↔ Overworld (`÷8 / ×8`) coordinate conversion, and non-blocking structure icon rendering.
   - **`Map2dRenderer`:** Passes `NativeImage.getPixelBytes()` directly across FFM to Rust, rasterizes an anti-aliased SDF vector player chevron arrow at constant pixel size, and uploads to GPU via `NativeImage.writeToGpuTexture` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` (100% compatible with Vulkan and OpenGL). Skips redundant uploads via frame dirty-checking.

2. **Native Rust Core (`rust-core/`, `unsafe_code = "deny"` outside `map-ffi`):**
   - **`map-core`:** Domain coordinates (`±30,000,000`), dimensions, `RM3B` v1 binary batch encoder/decoder with strict payload limits, top-surface extractor, and `O(1)` `HashMap` + lazy-timestamp `VecDeque` LRU `WorldCache` storing compact `2 KiB` `SurfaceChunk` entries (~32 MiB for 16,000 chunks).
   - **`map-gen`:**
     - **MC 26.4.1 Worldgen:** `Xoroshiro128++` (MD5 `RandomSupport`), `LegacyRandomSource`, `NormalNoise` / `PerlinNoise` / `SimplexNoise`, clean-room 3D Overworld cubic Hermite splines (`splines.rs`), 66-biome 3D/6D `ClimateRTree` (including 26.4.1 `sulfur_caves` & `ice_caves`), and `TheEndBiomeSource`.
     - **Safe-Rust `cubiomes` Port (`cubiomes_ext.rs` & `structures.rs`):** All 26 structure & feature kinds (including 26.4.1 `AbandonedCamp`), rotated Jigsaw bounding-box solvers, recursive `EndCityPieces` Elytra-ship solver, 128 concentric Stronghold rings, and 1.21.2+ seed spawn estimator.
     - **Dual Non-Blocking Background Workers & Procedural Top-Down Terrain (`terrain.rs`):** `TileCache` (`rustmap-tile-worker`, 2,048-tile LRU supporting both `TileStyle::Terrain` and `TileStyle::Biome`, coarse-first LOD pyramid, bilinear parent filtering, 220 ms smoothstep crossfade, division-free `TileRowCursor`) and `StructureCache` (`rustmap-struct-worker` + `rustmap-strongholds`, two-generation 131k-entry `RegionStore`, `< 0.05 ms` render-thread reads).
   - **`map-ffi`:** Panic-safe (`catch_unwind`) C-ABI v12 layer (`rm_*` exports) with scanline-cached `rayon` compositing, 240 ms smooth real-chunk replacement (`recent_chunks`), and atomic `LIVE_OBJECTS` leak verification.
