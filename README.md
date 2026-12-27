# RustMap3D

> **Languages:** English | [Русский](README.ru.md)

**RustMap3D** is a client-side Fabric mod for **Minecraft 26.4.1** that renders an interactive, fullscreen in-game **2D & 3D world map** while offloading heavy chunk decoding, multi-threaded (`rayon`) speculative seed-based terrain generation, top-down 2D map rendering, and 3D mesh construction to a native **Rust** engine via the Java **Foreign Function & Memory (FFM) API**.

Rendering uses Minecraft 26.4.1's native **RenderPearl / Blaze3D** graphics API (`GpuDevice`, `CommandEncoder`, `RenderPass`, `RenderPipeline`, `GpuBuffer`, `GpuTexture`, `TextureTarget`) — working natively on both **Vulkan** (default in 26.4.1) and **OpenGL** with zero raw LWJGL OpenGL calls.

---

## Key Features Implemented

- **Minecraft 26.4.1 / Java 25–27:** Single-tier `--release 25` Fabric mod (Fabric Loom `1.20.2`, Fabric Loader `>= 0.20.1`, Fabric API `0.170.1+26.4.1`), runs out of the box without `--enable-native-access=ALL-UNNAMED`.
- **Vulkan + OpenGL Native Rendering:** Zero raw OpenGL calls; 2D map renders into a `GpuTexture` (`RGBA8_UNORM`) and 3D terrain renders into a `TextureTarget` (`RGBA8_UNORM` + `D32_FLOAT`) with Vulkan/OpenGL clip-space depth (`isZZeroToOne`) handled automatically.
- **Clean Terrain Visuals:** Non-full decorative blocks (tall grass, flowers, ferns, saplings, bushes, torches, carpets, snow layers) are filtered out during chunk extraction so surface terrain is clean and smooth without "green spikes".
- **Large-Radius Seed Map (2D & 3D):**
  - Multi-threaded (`rayon`) deterministic terrain & biome generator in `map-gen` (Overworld, Nether, End) with configurable radius (`32 / 64 / 96 / 128` chunks) and bounded RAM caching.
  - Automatic seed detection in singleplayer (`IntegratedServer`) + manual seed input box for multiplayer servers.
  - Instant **2D / 3D toggle** (`View: 2D` / `View: 3D` button or `V` key) sharing the same camera center and zoom.
  - Real explored chunks seamlessly override speculative seed terrain so player builds remain visible over the surrounding world.

---

## Controls (In-Game Map)

| Input | Action |
| :--- | :--- |
| `M` | Open / close fullscreen 2D/3D World Map |
| `V` (or `View: 2D/3D` button) | Toggle between 2D top-down map and 3D perspective terrain |
| `Left Mouse Drag` | Pan in 2D mode / Orbit (`yaw` / `pitch`) in 3D mode |
| `Right / Middle Mouse Drag` or `WASD` / `Arrows` | Smooth horizontal panning across the world |
| `Mouse Wheel` or `Q` / `E` / `-` / `=` | Exponential zoom (`16m` .. `4096m`) with automatic 3D LOD `0..4` |
| `Space` / `Home` | Re-center camera on player |
| `R` | Re-center on player & reset default North-up view |

---

## Repository Layout

```text
rustmap3d/
├── rust-core/             # Native Rust workspace (100% safe Rust outside map-ffi)
│   ├── map-core/          # Coordinates, dimensions, RM3B batch wire codec, surface slicer, LRU + mesh epochs
│   ├── map-gen/           # Deterministic noise, biomes & rayon parallel seed terrain generator
│   ├── map-mesh/          # 28-byte Vertex, LOD 0..4, greedy 3D surface mesher & 3D player marker
│   └── map-ffi/           # Panic-safe C-ABI v4 cdylib (seed gen, parallel 2D RGBA renderer, zero-copy meshes)
├── minecraft-mod/         # Fabric 26.4.1 client mod (--release 25, Java 25–27 compatible)
│   ├── src/main/          # WorldMap3dScreen (2D/3D + seed/radius UI), RenderPearl 2D/3D renderers, FFM bridge
│   └── src/test/          # JUnit 5 FFM (ABI v4), speculative gen, 2D render, GPU lifecycle & camera tests
└── docs/
    ├── en/                # Architecture & FFI ABI documentation (English)
    └── ru/                # Архитектура и спецификация FFI ABI (Русский)
```

---

## Runtime & Build Requirements

| Component | Requirement | Notes |
| :--- | :--- | :--- |
| **Minecraft** | `26.4.1` + Fabric Loader `>= 0.20.1` + Fabric API `0.170.1+26.4.1` | Client-side only, Vulkan & OpenGL |
| **Java (Runtime & Build)** | **Java 25–27** | Compiled with `--release 25`; runs out of the box without `--enable-native-access=ALL-UNNAMED` |
| **Rust** | Stable `>= 1.85` (Edition 2024) | Plus `rayon` for multi-threaded generation & 2D rendering |

---

## Building & Running Quality Gates

### 1. Rust Native Core (`rust-core/`)

```bash
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 2. Fabric Mod (`minecraft-mod/`)

```bash
cd minecraft-mod
./gradlew build
```

---

## Documentation

- [Architecture Overview](docs/en/architecture.md)
- [C-ABI & Java FFM Contract](docs/en/ffi-abi.md)

## License

Licensed under the [MIT License](LICENSE).
