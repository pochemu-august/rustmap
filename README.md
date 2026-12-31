# RustMap

[![CI](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml/badge.svg)](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/pochemu-august/rustmap?include_prereleases&color=4da3ff)](https://github.com/pochemu-august/rustmap/releases)
[![Minecraft](https://img.shields.io/badge/Minecraft-26.4.1-62B47A?logo=minecraft&logoColor=white)](https://fabricmc.net/)
[![Fabric](https://img.shields.io/badge/Loader-Fabric%200.20+-dbd0b4)](https://fabricmc.net/)
[![Java](https://img.shields.io/badge/Java-25%E2%80%9327%20FFM-ED8B00)](https://openjdk.org/projects/panama/)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-5ec28b.svg)](LICENSE)

> **Languages:** **English** | [Русский](README.ru.md)

**RustMap** is a high-performance, client-side Fabric mod for **Minecraft 26.4.1** that renders an interactive, infinite in-game **2D Seed & Top-Down Terrain Atlas** across the full **±30,000,000** world — combining realistic `MinecraftSearch`-style top-down terrain synthesis & UI with seamless replacement by real explored chunks.

All heavy computation — exact Minecraft 26.4.1 3D climate & analytical continuous terrain splines, procedural top-down terrain synthesis (bathymetry, icebergs, beaches, cliffs, forest canopies), a full safe-Rust port of [`Cubitect/cubiomes`](https://github.com/Cubitect/cubiomes) extended to 26.4.1, progressive multi-resolution LOD `rayon` workers, and division-free scanline compositing — runs in a native **Rust** core (`rustmap_native`) bridged via **Java 25+ Foreign Function & Memory (FFM) API** (C-ABI v12) with **zero render-thread stalls**.

---

## Highlights

- **Exact Minecraft 26.4.1 Worldgen & Biome Engine (`map-gen`):**
  - Bit-accurate `Xoroshiro128++` (RFC 1321 MD5 `RandomSupport`), 48-bit `LegacyRandomSource`, `NormalNoise`, `PerlinNoise`, and `SimplexNoise`.
  - Clean-room 3D Overworld cubic Hermite terrain splines (`offset`, `factor`, 3D `depth`, `preliminary_surface_level`), full **66-biome** 6D climate R-tree (including all 5 underground cave biomes: `deep_dark`, `lush_caves`, `dripstone_caves`, and 26.4.1 `sulfur_caves` & `ice_caves`), Nether multi-noise, and `TheEndBiomeSource` (with accurate inner void ring & 3D `EndSurfaceNoise`).
  - Verified 1:1 against vanilla `minecraft-26.4.1.jar` in `VanillaBiomeParityTest`.
- **All 26 Structures, Variants & Spawn Solver (Safe-Rust `cubiomes` Port):**
  - **Overworld (19):** Village (*5 pools + Zombie flag*), Pillager Outpost (*0.2 reducer + 10-chunk exclusion + rotated sample*), Desert Pyramid, Jungle Temple, Swamp Hut, Ocean Monument (*Y=36 deep ocean + 29-block volume*), Woodland Mansion (*incl. Pale Garden*), Ancient City (*rotated Jigsaw `city_center` at Y=-27*), Stronghold (*exact 128 concentric rings*), Trial Chambers (*exact Y in -40..-20*), Shipwreck (*Beached flag*), Ruined Portal (*Giant & Underground flags*), Igloo (*Basement flag*), Buried Treasure, Mineshaft (*Mesa variant*), Ocean Ruins, Trail Ruins, **Abandoned Camp (MC 26.4.1)**, Amethyst Geode (*exact Y*), Desert Well, plus exact seed **World Spawn** estimation.
  - **Nether (4):** Nether Fortress, Bastion Remnant (*Treasure Bastion flag + basalt deltas Fortress fallback*), Ruined Portal, Nether Fossil.
  - **The End (3):** End City, **End City with Ship / Elytra** (*full recursive `EndCityPieces` AABB collision solver*), End Gateway.
- **Realistic Top-Down Terrain View (`T`) + Seamless Real-Chunk Replacement:**
  - Synthesizes unexplored regions as if chunks were already loaded from above: ocean bathymetry, Frozen Ocean snow-capped icebergs & ice floes with water shadows, sandy/stony beaches, steep mountain stone & 17-band Badlands terracotta strata, altitude snowlines, procedural forest canopies with NW sun crown drop-shadows, glowing Nether lava basins, and End outer islands.
  - As you explore in-game, real loaded chunks (with exact small lava ponds, cave openings, paths, and player builds) smoothly dissolve (240 ms) over the predicted terrain. Toggle between **Top-Down Terrain View** and **Classic Biome Palette** anytime with **`T`**.
- **Immersive MinecraftSearch-Inspired Dark-Emerald UI & Effects:**
  - Dynamic top/left world coordinate rulers (`X →`, `Z ↓`), 3-dimension preview switcher (`Overworld` / `Nether` / `The End` with automatic `÷8 / ×8` scaling), inline **`X / Z / Go!`** jump bar, left animated slide-out tool drawer, right layer & `+/-` zoom dock, bottom 1-click structure quick-filter bar, live colored biome swatch pill, cursor-anchored smooth zoom, and expanding radar target pulses.
- **Web-Smooth Progressive LOD Pyramid:**
  - **Dual Async `rayon` Workers:** Missing 2D biome tiles (`TileCache`, 2,048-tile LRU + 220 ms crossfade + parent-tile fallback) and uncached structure regions (`StructureCache`, two-generation 131k-entry region store + incremental 128-ring strongholds) both run asynchronously off the render thread (`< 0.05 ms` UI queries).
  - **Scanline-Cached Compositor & `O(1)` Surface Cache:** Horizontal scanline cursors deduplicate tile, chunk, and slime-chunk lookups by 20–60× while `WorldCache` stores compact `2 KiB` 16×16 top surfaces (~32 MiB for 16,000 explored chunks).
- **Persistent Explored Chunks, Custom Waypoints & Death Markers:**
  - Explored real chunks (with Nether roof slicing, snow/ice fidelity, and 5×5 biome-blend border alignment) are saved per world & dimension as compressed `.rmr` region files under `<gameDir>/rustmap/worlds/`.
  - Create color- and icon-coded **Waypoints**, inspect or delete **Death Points**, toggle **16×16 Chunk Grid / 512×512 Region Borders** and **Slime Chunks**, jump to typed `X, Z` coordinates, or convert **Nether ↔ Overworld (`÷8 / ×8`)** from the right-click context menu.
- **Native Minecraft 26.4.1 Graphics & Mod Menu Settings:**
  - Built on `NativeImage` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` — **100% compatible with both Vulkan (default in 26.4.1) and OpenGL**, zero raw GL calls.
  - Compiled with `--release 25` (runs on **Java 25, 26, and 27** without `--enable-native-access=ALL-UNNAMED`).
  - Integrated **Settings** screen (in-map toolbar + **Mod Menu**) stored in `config/rustmap.properties` (structure prediction disabled by default behind an explicit accuracy notice).

---

## Architecture

```mermaid
flowchart LR
    subgraph JVM["Minecraft 26.4.1 Client (Java 25+ / Vulkan & OpenGL)"]
        UI["WorldMapScreen & Config"]
        R2D["Map2dRenderer (NativeImage + Vector Arrow)"]
        EXT["LoadedChunkExtractor & .rmr Disk Cache"]
        FFM["FfmNativeBridge (java.lang.foreign)"]
    end

    subgraph RUST["rustmap_native (Safe Rust + C-ABI v11)"]
        ABI["map-ffi (Panic-Safe C-ABI v11)"]
        WC["map-core: O(1) Surface WorldCache & RM3B Codec"]
        TC["map-gen: Async TileCache + TileRowCursor"]
        SC["map-gen: Async StructureCache (26 Kinds + cubiomes)"]
        GEN["map-gen: MC 26.4.1 Noises, 3D Splines & 66-Biome R-Tree"]
    end

    UI --> R2D
    UI --> FFM
    EXT --> FFM
    R2D <-->|"Direct ByteBuffer"| FFM
    FFM <-->|"Zero-Copy FFM"| ABI
    ABI --> WC
    ABI --> TC
    ABI --> SC
    TC -->|"rayon pool"| GEN
    SC -->|"rayon pool"| GEN
```

---

## Controls & Shortcuts

| Input | Action |
| :--- | :--- |
| `M` | Open / close fullscreen 2D World Atlas |
| `Left Drag` or `WASD` / `Arrows` | Smooth pan anywhere across `±30,000,000` blocks |
| `Mouse Wheel` or `Q` / `E` / `-` / `=` | Smooth exponential zoom (`0.25` .. `96` blocks/pixel) |
| `Right Click` | Context menu: **Teleport** (smart pin snap & Y), **Add Waypoint**, **Copy X, Z**, **Nether ↔ Overworld (`÷8 / ×8`)**, **Center** |
| `T` | Switch between **Top-Down Realistic Terrain View** and **Classic Biome Palette** |
| `C` | Toggle explored real chunks overlay |
| `F` | Open / close 3-tab drawer (`Structs` / `Biomes` / `Points`) & `X, Z` coordinate jump |
| `G` | Toggle Xaero-style `16×16` chunk grid & `512×512` region borders |
| `I` | Toggle top-right telemetry & world seed pill (click pill to copy seed) |
| `Space` / `Home` | Center map on player |
| `R` | Center on player & reset zoom |
| `Esc` / `M` | Close active modal / close map |

---

## Monorepo Layout

```text
rustmap/
├── rust-core/                 # Native Rust workspace (unsafe denied outside map-ffi; 1 external dep: rayon)
│   ├── map-core/              # Coordinates, dimensions, RM3B binary chunk codec, surface extractor, O(1) LRU WorldCache
│   ├── map-gen/               # MC 26.4.1 PRNGs/noises, 3D splines, 66-biome R-tree, cubiomes port, async tile & structure workers
│   └── map-ffi/               # Panic-safe C-ABI v11 cdylib (`rustmap_native`) + leak tracking (`LIVE_OBJECTS`)
├── minecraft-mod/             # Fabric 26.4.1 client mod (--release 25, Java 25–27, -Xlint:all -Werror)
│   ├── src/main/              # WorldMapScreen, RustMapConfigScreen, Map2dRenderer, WorldMapDiskStorage, FfmNativeBridge
│   ├── src/modmenuStub/       # Compile-only ModMenuApi stub (zero hard runtime dependency)
│   └── src/test/              # JUnit 5 FFM ABI v11 tests, disk/config security tests & VanillaBiomeParityTest
└── docs/
    ├── en/                    # English architecture & C-ABI v11 specification
    └── ru/                    # Russian architecture & C-ABI v11 specification
```

---

## Installation

1. Install **Minecraft 26.4.1** with **Fabric Loader `0.20.1+`** and **Fabric API** (plus optional **Mod Menu**).
2. Download the latest `rustmap-<version>.jar` from [**GitHub Releases**](https://github.com/pochemu-august/rustmap/releases) and place it in `<gameDir>/mods/`.
3. Launch the game and press **`M`** in any world!

---

## Building & Quality Gates

Requirements: **Rust 1.85+** (`stable`, plus optional `nightly` with `miri` and `cargo-mutants`) and **JDK 25+**.

```bash
# 1. Rust formatting, strict pedantic Clippy, unit/integration tests
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Optional deep audits: Undefined Behavior / leak check (Miri) & mutation testing
cargo +nightly miri test -p map-core
cargo mutants -p map-core

# 2. Fabric mod build + FFM & Vanilla MC 26.4.1 parity test suite
cd ../minecraft-mod
./gradlew clean build --no-daemon
```

The distributable mod JAR (with the release native library embedded under `natives/<os>-<arch>/`) is produced at `minecraft-mod/build/libs/rustmap-1.0.0.jar`.

---

## Documentation

- **English:** [Architecture Overview](docs/en/architecture.md) · [C-ABI v12 & Java FFM Contract](docs/en/ffi-abi.md) · [Changelog](CHANGELOG.md)
- **Русский:** [Обзор архитектуры](docs/ru/architecture.md) · [Контракт C-ABI v12 и Java FFM](docs/ru/ffi-abi.md)

## License & Acknowledgments

- Licensed under the [MIT License](LICENSE).
- Structure variant, Jigsaw bounding-box, End City piece, and spawn estimation algorithms in `rust-core/map-gen/src/cubiomes_ext.rs` are a clean memory-safe Rust port of [**Cubitect/cubiomes**](https://github.com/Cubitect/cubiomes) (`Copyright (c) 2020 Cubitect`, MIT License — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
