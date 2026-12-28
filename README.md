# RustMap Atlas (RustMap3D)

> **Languages:** English | [Русский](README.ru.md)

**RustMap Atlas** is a client-side Fabric mod for **Minecraft 26.4.1** that renders an interactive, infinite in-game **2D Seed Map Atlas** across the full **±30,000,000** world — like **Chunkbase Seed Map** directly inside Minecraft — with explored real chunks seamlessly overlaid on top.

All heavy computation — exact vanilla Minecraft 26.4.1 biome generation, `rayon` parallel tile rendering, LRU tile caching, and explored chunk decoding — runs in a native **Rust** engine bridged via Java 25+ **Foreign Function & Memory (FFM) API**.

---

## Key Features

- **Exact Vanilla Minecraft 26.4.1 Biome Engine (Rust):**
  - Bit-accurate `Xoroshiro128++` (with RFC 1321 MD5 `RandomSupport`), 48-bit `LegacyRandomSource`, Minecraft 26.4.1 `NormalNoise` (`base_octave` / `base_amplitude` / `amplitude_modifiers`), `PerlinNoise`, and `SimplexNoise`.
  - Exact 6D Climate R-tree (`OverworldBiomeBuilder` + `Preset.NETHER`, all 62 vanilla 26.4.1 biomes including `pale_garden` and `dappled_forest`) and `TheEndBiomeSource`.
  - Verified by `VanillaBiomeParityTest` directly against Minecraft 26.4.1's `RandomState` & `Climate.Sampler` across Overworld, Nether, and The End.
  - Chunkbase-inspired high-contrast biome palette with subtle relief hillshading and biome-border definition.
- **Infinite Tiled 2D Atlas (±30,000,000):**
  - No fixed pre-generation radius or RAM explosion: only visible `128×128` tiles at the current zoom level (`1`..`64` blocks/pixel) are generated on-demand via `rayon` and cached in a bounded LRU cache.
  - Smooth pan and zoom from individual block detail out to multi-ten-thousand-block continental overviews.
- **Explored Chunk Overlay & Cursor Biome HUD:**
  - Real loaded chunks (filtering out decorative non-full blocks like grass/flowers) seamlessly overlay the seed biome map; toggleable anytime with `C` or the **Explored: ON/OFF** button.
  - Live HUD readout of cursor world coordinates `(X, Z)` and exact vanilla biome name under the mouse pointer.
  - Automatic seed detection in singleplayer (`IntegratedServer`) + manual seed input box for multiplayer servers.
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
| `C` (or `Explored: ON/OFF` button) | Toggle explored real chunks overlay over seed biomes |
| `Space` / `Home` | Center map on player |
| `R` | Center on player & reset zoom |
| `Esc` / `M` | Close map |

---

## Repository Layout

```text
rustmap3d/
├── rust-core/             # Native Rust workspace (safe Rust outside map-ffi)
│   ├── map-core/          # Coordinates, dimensions, RM3B batch chunk codec, surface extractor, LRU cache
│   ├── map-gen/           # Exact MC 26.4.1 PRNGs, NormalNoise/SimplexNoise, 6D R-tree, Chunkbase palette, tiled LRU
│   └── map-ffi/           # Panic-safe C-ABI v5 cdylib (seed biomes, rayon tiled 2D render, real chunk overlay)
├── minecraft-mod/         # Fabric 26.4.1 client mod (--release 25, Java 25–27)
│   ├── src/main/          # WorldMap3dScreen, Map2dRenderer (vector arrow), Map2dCamera, FFM bridge
│   └── src/test/          # JUnit 5 FFM ABI v5 tests & VanillaBiomeParityTest against MC 26.4.1
└── docs/
    ├── en/                # Architecture & FFI ABI documentation (English)
    └── ru/                # Архитектура и спецификация FFI ABI (Русский)
```

---

## Building & Quality Gates

```bash
# 1. Rust Native Core
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 2. Fabric Mod (builds Rust release cdylib + compiles Java 25 + runs FFM & VanillaBiomeParityTest)
cd ../minecraft-mod
./gradlew clean build --no-daemon
```

## License

Licensed under the [MIT License](LICENSE).
