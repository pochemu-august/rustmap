# RustMap3D

> **Languages:** English | [Русский](README.ru.md)

**RustMap3D** is a client-side Fabric mod for **Minecraft 1.21.4** that renders an interactive, fullscreen in-game 3D world map while offloading heavy terrain processing, speculative seed-based terrain generation, and 3D mesh construction to a native **Rust** engine via the Java **Foreign Function & Memory (FFM) API**.

---

## Project Status — Phase 2 (In-Game OpenGL 3D World Map)

- [x] **Phase 0:** Monorepo scaffold, Rust workspace (`map-core`, `map-gen`, `map-mesh`, `map-ffi`), Fabric 1.21.4 mod, zero-leak C-ABI ↔ Java 22+ FFM bridge, bilingual docs, quality gates.
- [x] **Phase 1:** Compact `RM3B` paletted-section batch wire format, top-surface & Y-slice extractor, bounded LRU chunk & mesh caches with 4-neighbour dirty invalidation, greedy 3D surface mesher with cross-chunk hidden-face culling and 5 LOD levels (`Lod0`..=`Lod4`).
- [x] **Phase 2:** Fullscreen OpenGL 3.2+ Core 3D world map screen (`M` key), zero-copy `nglBufferData` GPU uploads directly from FFM `MemorySegment` addresses, strict VAO/VBO/EBO VRAM lifecycle & `GlStateGuard` state hygiene, tick-budgeted event-driven chunk extraction, 3D directional player marker, and orbit/pan/zoom 3D camera.
- [ ] **Phase 3:** Dimension modes (The End islands, dynamic Y-slice mode for The Nether) and Day / Night lighting shaders.
- [ ] **Phase 4:** Background multi-threaded speculative terrain generation from world seed with configurable radius and CPU/RAM budgets.
- [ ] **Phase 5:** Final optimization, user guide, and GitHub Release.

---

## Controls (In-Game 3D Map)

| Input | Action |
| :--- | :--- |
| `M` | Open / close fullscreen 3D World Map |
| `Left Mouse Drag` | Orbit camera rotation (`yaw` / `pitch`) |
| `Right / Middle Mouse Drag` or `WASD` / `Arrows` | Smooth horizontal panning across the world |
| `Mouse Wheel` or `Q` / `E` / `-` / `=` | Exponential zoom (`16m` .. `1536m`) with automatic chunk LOD `0..4` |
| `Space` / `Home` | Re-center camera on player |
| `R` | Re-center on player & reset default North-up view |

---

## Repository Layout

```text
rustmap3d/
├── rust-core/             # Native Rust workspace (100% safe Rust outside map-ffi)
│   ├── map-core/          # Coordinates, dimensions, RM3B batch wire codec, surface slicer, LRU + mesh epochs
│   ├── map-gen/           # World seed parsing (Java hashCode parity) & SplitMix64 chunk seeding
│   ├── map-mesh/          # 28-byte Vertex, LOD 0..4, greedy 3D surface mesher & 3D player marker
│   └── map-ffi/           # Panic-safe C-ABI v3 cdylib with zero-copy mesh pointers & leak tracking
├── minecraft-mod/         # Fabric 1.21.4 client mod
│   ├── src/main/          # Java 21 bytecode: WorldMap3dScreen, OpenGL 3D renderer, VRAM manager, camera
│   ├── src/ffm/           # Java 22 bytecode: finalized java.lang.foreign (JEP 454) bridge
│   └── src/test/          # JUnit 5 FFM, zero-VRAM-leak lifecycle, and 3D camera matrix tests
└── docs/
    ├── en/                # Architecture & FFI ABI v3 specification (English)
    └── ru/                # Архитектура и спецификация FFI ABI v3 (Русский)
```

---

## Runtime & Build Requirements

| Component | Requirement | Notes |
| :--- | :--- | :--- |
| **Minecraft** | `1.21.4` + Fabric Loader `>= 0.16.9` + Fabric API | Client-side only |
| **Java (Runtime)** | **Java 22+** recommended (`Java 21` gracefully degrades) | Finalized FFM API (JEP 454) requires Java 22+. Add `--enable-native-access=ALL-UNNAMED` to JVM args to silence restricted-call warnings. |
| **Java (Build)** | JDK `22`–`27` | Compiles `main` with `--release 21` and `ffm` with `--release 22` |
| **Rust** | Stable `>= 1.85` (Edition 2024) + Nightly (`miri`) | Plus `cargo-mutants` for mutation testing |

---

## Building & Running Quality Gates

### 1. Rust Native Core (`rust-core/`)

```bash
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo +nightly miri test --workspace
cargo mutants --workspace
```

### 2. Fabric Mod (`minecraft-mod/`)

```bash
cd minecraft-mod
./gradlew build
```

---

## Documentation

- [Architecture Overview](docs/en/architecture.md)
- [C-ABI v3 & Java FFM Contract](docs/en/ffi-abi.md)

## License

Licensed under the [MIT License](LICENSE).
