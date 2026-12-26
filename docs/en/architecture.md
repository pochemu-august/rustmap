# Architecture Overview

> **Languages:** English | [Русский](../ru/architecture.md)

## Design Goals

1. **Zero-stutter client frame times:** Chunk extraction encodes entire rings of non-empty 16×16×16 sections into a single compact binary batch (`RM3B` v1) with zero per-block FFI calls. Surface slicing, caching, LOD downsampling, and 3D mesh generation execute inside Rust outside the JVM heap.
2. **Strict memory safety & deterministic testing:** `map-core`, `map-gen`, and `map-mesh` forbid `unsafe` (`unsafe_code = "deny"`) and avoid thread-pool coupling (`rayon` is kept out of pure algorithms) so `cargo +nightly miri test` and `cargo mutants` validate every core data structure and meshing path deterministically.
3. **Compact GPU geometry:** `map-mesh` emits chunk-local `f32` positions (`x, z ∈ [0, 16]`, `y` = world elevation) to eliminate floating-point jitter near `±30,000,000`, merges coplanar top faces in 2D and side strips in 1D, culls hidden faces across chunk boundaries, and supports 5 power-of-two LOD levels (`Lod0`..=`Lod4`).

---

## Data & Meshing Pipeline (Phase 1)

```mermaid
flowchart LR
    MC["ClientLevel Loaded Chunks\n(skip hasOnlyAir sections)"] --> Batch["ChunkBatchWriter\nCompact RM3B Binary Packet"]
    Batch -- "Single FFM Call\nrm3d_ingest_chunks" --> Wire["map-core::wire\nSafe Bounds-Checked Decoder"]
    Wire --> Cache["map-core::cache::WorldCache\nBounded LRU + 4-Neighbour Dirty Set"]
    Cache --> Slicer["map-core::surface\nTop Surface & Optional Y-Slice"]
    Slicer --> Mesher["map-mesh::mesher\nLOD 0..4 + Greedy + Border Culling"]
    Mesher --> MeshCache["Arc-Backed Mesh Cache\nrm3d_build_chunk_mesh"]
```

---

## Key Subsystems

### 1. Compact `RM3B` Binary Wire Format (`map-core::wire` / `ChunkBatchWriter`)
- Transfers `0..=1024` chunks in one contiguous little-endian buffer.
- Air-only sections are omitted completely on the Java side via `LevelChunkSection#hasOnlyAir()`.
- Non-empty sections use an adaptive palette encoding:
  - `palette_len == 1` (uniform solid stone/deepslate/water): **0 voxel index bytes** (11 bytes total for 4,096 blocks).
  - `2 <= palette_len <= 256`: `4,096` `u8` indices.
  - `257 <= palette_len <= 4,096`: `8,192` `u16` indices.
- Block light (`0..=15`) uses a 1-byte mode tag: `0` for dark sections (**0 payload bytes**) or `1` for `2,048` packed 4-bit nibble bytes.

### 2. Surface Slicing & Floating-Island Floor Tracking (`map-core::surface`)
- `extract_surface(chunk, max_y_inclusive)` scans top-down (skipping invisible sections in O(1)) to find each column's highest visible block (`top_y`), colour, fluid flag, and effective surface block light (`max(emission, light_self, light_above)`).
- From `top_y`, it walks downward through contiguous visible blocks to record `floor_y`, stopping at the first air cavity so floating islands (e.g. The End) terminate cleanly at their true underside instead of stretching walls to `min_y`.

### 3. Bounded LRU Cache & 4-Neighbour Dirty Propagation (`map-core::cache`)
- `WorldCache` bounds memory to `max_chunks` (default `4,096`) using a strictly monotonic logical clock for deterministic LRU eviction.
- Inserting a new chunk, changing an existing chunk's visible surface, or evicting an old chunk automatically marks the chunk and its **4 cardinal neighbours** (`N, S, W, E`) dirty and drops stale cached LOD meshes so cross-chunk seams stay watertight.

### 4. Greedy 3D Surface Mesher & LOD (`map-mesh`)
- **LOD Levels:** `Lod0` (16×16 cells, 1×1 blocks), `Lod1` (8×8), `Lod2` (4×4), `Lod3` (2×2), `Lod4` (1×1 summary quad). Downsampling averages non-void heights and RGBA channels while preserving void holes and peak block light.
- **Hidden-Face Culling:** Bottom (`-Y`) faces are never emitted. Cardinal vertical faces (`-Z, +Z, -X, +X`) are emitted **only** where `cell.top_y > neighbor.top_y` (partial strip `[neighbor.top_y + 1, cell.top_y + 1]`) or adjacent to a known void column (`[cell.floor_y, cell.top_y + 1]`). Unloaded outer world borders default to `UnloadedBorderPolicy::Cull`.
- **Greedy Merging:** Coplanar top quads sharing `(top_y, rgba)` merge in 2D (a flat 16×16 plain or ocean chunk produces **4 vertices / 2 triangles**); exposed vertical side strips merge in 1D along each edge.
