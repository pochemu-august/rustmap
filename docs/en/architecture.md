# Architecture Overview

> **Languages:** English | [Русский](../ru/architecture.md)

## Design Goals

1. **Zero-stutter client frame times:** Heavy chunk decoding, speculative terrain math, and 3D mesh generation run outside the JVM heap inside a Rust core so they neither allocate GC pressure nor stall Minecraft's render thread.
2. **Strict memory safety across FFI:** All workspace crates forbid `unsafe` (`unsafe_code = "deny"`), isolating raw pointer handling exclusively to `map-ffi`, where every `unsafe` block is documented, tested under **Miri**, and backed by paired ownership release functions.
3. **Clean Java 21 / Java 22+ split:** Minecraft 1.21.4 targets Java 21, where the Foreign Function & Memory API was still a preview feature (requiring `--enable-preview` locked to exact JDK 21), whereas Java 22 finalized FFM (JEP 454).

---

## Multi-Release Source-Set Strategy (`main` vs `ffm`)

```mermaid
flowchart LR
    MC["Minecraft 1.21.4 Client\n(Java 21 bytecode)"] --> Client["RustMap3dClient\n(src/main, --release 21)"]
    Client --> Loader["NativeLibraryLoader\nRuntime.version().feature() >= 22?"]
    Loader -- "Java 21" --> Fallback["Graceful Fallback\nLog + In-game Chat Notice"]
    Loader -- "Java 22+" --> FFM["FfmNativeBridge\n(src/ffm, --release 22)"]
    FFM -- "java.lang.foreign\nDowncall MethodHandles" --> FFI["rustmap3d_native\n(map-ffi C-ABI)"]
    FFI --> Core["map-core / map-gen / map-mesh"]
```

- `src/main` compiles with `--release 21` and contains `RustMap3dClient`, `NativeBridge`, `PlayerInfo`, and `NativeLibraryLoader`. It has zero imports from `java.lang.foreign`, ensuring Fabric Loader and Mixin can inspect every main class on any Java 21+ runtime.
- `src/ffm` compiles with `--release 22` and implements `NativeBridge` via finalized `java.lang.foreign` (`Arena`, `Linker`, `SymbolLookup`, `MemorySegment`). `NativeLibraryLoader` loads `FfmNativeBridge` via reflection only after verifying `Runtime.version().feature() >= 22`.

---

## Rust Workspace Crates (`rust-core/`)

| Crate | Responsibility (Phase 0) | Planned Expansion |
| :--- | :--- | :--- |
| `map-core` | Floor-consistent world → block → chunk → region coordinate conversions (`±30,000,000` validation), vanilla dimension registry & height ranges, yaw normalization, cardinal facing, and `PlayerState::summarize`. | Chunk height/color snapshots, LRU/bounded mesh cache, Nether dynamic Y-slice filters (Phases 1–3). |
| `map-gen` | `WorldSeed::parse` matching vanilla Java `Long.parseLong` / UTF-16 `String.hashCode()` behavior, bijective `splitmix64`, and deterministic `chunk_seed(seed, chunk_pos)`. | Multi-threaded (`rayon`) speculative 3D terrain elevation & biome tinting with CPU/RAM budgets (Phase 4). |
| `map-mesh` | `#[repr(C)]` 28-byte interleaved `Vertex` (`position: [f32; 3]`, `normal: [f32; 3]`, `color: RGBA8`), `bytemuck` zero-copy byte slices, and bounds-checked `MeshBuffer`. | Greedy/surface 3D terrain meshing, ambient occlusion, night block-light attributes, and LOD levels (Phases 1–3). |
| `map-ffi` | Thin C-ABI layer (`cdylib` + `rlib`), `catch_unwind` panic firewall, atomic live-object tracking, and player pose ingestion (`rm3d_player_update`, `rm3d_context_describe`). | Chunk ingestion and zero-copy native mesh buffer descriptors for OpenGL upload (Phases 1–2). |
