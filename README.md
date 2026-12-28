# RustMap

[![CI](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml/badge.svg)](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/pochemu-august/rustmap?include_prereleases)](https://github.com/pochemu-august/rustmap/releases)
[![Minecraft](https://img.shields.io/badge/Minecraft-26.4.1-62B47A)](https://fabricmc.net/)

> **Languages:** English | [Русский](README.ru.md)

**RustMap** is a client-side Fabric mod for **Minecraft 26.4.1** that renders an interactive, infinite in-game **2D Seed Map Atlas** across the full **±30,000,000** world (like Chunkbase Seed Map inside Minecraft) with explored real chunks seamlessly overlaid on top.

All heavy computation — exact vanilla Minecraft 26.4.1 biome generation, non-blocking background `rayon` tile rendering, LRU tile caching, and explored chunk decoding — runs in a native **Rust** engine bridged via Java 25+ **Foreign Function & Memory (FFM) API**.

---

## Key Features

- **Exact Vanilla Minecraft 26.4.1 Biome Engine (Rust):**
  - Bit-accurate `Xoroshiro128++` (RFC 1321 MD5 `RandomSupport`), 48-bit `LegacyRandomSource`, Minecraft 26.4.1 `NormalNoise` + legacy Nether FBM, `PerlinNoise`, and `SimplexNoise`.
  - Exact 6D Climate R-tree (`OverworldBiomeBuilder` + `Preset.NETHER`, all 62 vanilla 26.4.1 biomes) and `TheEndBiomeSource`, verified 1:1 by `VanillaBiomeParityTest`.
  - Harmonized Chunkbase-style palette with topographic relief shading and biome-border definition.
- **Zero-Stall Async Tiled Atlas (±30,000,000):**
  - Dedicated background `rayon` tile worker with automatic stale-job cancellation, quart deduplication (16× faster at zoom 0, 4× at zoom 1), parent-tile fallback, and bounded LRU caching (`512` tiles ≈ 32 MiB RAM).
  - Smart frame dirty-check skips redundant CPU/GPU uploads whenever the map is static.
- **Persistent Explored Chunks & Death Points (Xaero-style):**
  - Explored chunks (with snow/ice preservation and per-block biome tinting) are saved per world & dimension as compressed 32×32 region files under `<gameDir>/rustmap/worlds/` and restored asynchronously on join.
  - World spawn (`Compass`) and recorded death locations (`Skeleton Skull`) are rendered directly on the map and persisted across sessions.
- **Vanilla Structure Locator, Item Icons & Search Drawer:**
  - Cached, `rayon`-parallelized vanilla structure finder (Villages, Outposts, Monuments, Mansions, Ancient Cities, Nether Fortresses, Bastions, End Cities, etc.) with real Minecraft item icons, per-structure filter switches, and nearest-structure search (`F`).
- **Right-Click Context Menu & Obsidian Dark UI:**
  - Right-click anywhere on the map to **Teleport**, **Copy X, Z**, or **Center**.
  - Unified dark UI with sound feedback, cursor biome readout, and clickable world seed info (`I`).
- **Crisp Vector Player Arrow:**
  - Smoothly rotated (`0–360°`) anti-aliased chevron arrow with a dark outline and constant screen-pixel size at any zoom level.
- **Minecraft 26.4.1 Native Rendering (Vulkan & OpenGL):**
  - Uses `NativeImage` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` (`GuiPipeline.TEXTURED`) with zero raw OpenGL calls.
  - Compiled with `--release 25` (Java 25–27 compatible), runs out of the box without `--enable-native-access=ALL-UNNAMED`.

---

## Controls

| Input | Action |
| :--- | :--- |
| `M` | Open / close fullscreen 2D World Atlas |
| `Mouse Drag` or `WASD` / `Arrows` | Pan anywhere across `±30,000,000` blocks |
| `Mouse Wheel` or `Q` / `E` / `-` / `=` | Smooth exponential zoom (`0.25` .. `96` blocks/pixel) |
| `C` | Toggle explored real chunks overlay over seed biomes |
| `F` | Open / close structure, spawn & death filter drawer |
| `I` | Toggle top-right telemetry & world seed info (click to copy seed) |
| `Right Click` | Open context menu (Teleport, Copy X/Z, Center) |
| `Space` / `Home` | Center map on player |
| `R` | Center on player & reset zoom |
| `Esc` / `M` | Close map |

---

## Repository Layout

```text
rustmap/
├── rust-core/             # Native Rust workspace (safe Rust outside map-ffi)
│   ├── map-core/          # Coordinates, dimensions, RM3B batch chunk codec, surface extractor, LRU cache
│   ├── map-gen/           # Exact MC 26.4.1 PRNGs, noises, 6D R-tree, async rayon tile cache, biome palette
│   └── map-ffi/           # Panic-safe C-ABI v6 cdylib (`rustmap_native`)
├── minecraft-mod/         # Fabric 26.4.1 client mod (--release 25, Java 25–27)
│   ├── src/main/          # WorldMapScreen, Map2dRenderer (vector arrow), Map2dCamera, FFM bridge
│   └── src/test/          # JUnit 5 FFM ABI v6 tests & VanillaBiomeParityTest against MC 26.4.1
└── docs/
    ├── en/                # Architecture & FFI ABI documentation (English)
    └── ru/                # Архитектура и спецификация FFI ABI (Русский)
```

---

## Building & Checks

```bash
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd ../minecraft-mod
./gradlew clean build --no-daemon
```

## Documentation

- [Architecture Overview](docs/en/architecture.md)
- [C-ABI v8 & Java FFM Contract](docs/en/ffi-abi.md)

## License

Licensed under the [MIT License](LICENSE).
