# Architecture Overview

> **Languages:** English | [Русский](../ru/architecture.md)

## End-to-End Pipeline (Phase 2)

```mermaid
flowchart LR
    Events["ClientChunkEvents\nLOAD / UNLOAD"] --> Queue["LoadedChunkExtractor\nMax 4 Chunks / Tick"]
    Queue -- "RM3B Batch\nrm3d_ingest_chunks" --> Cache["Rust WorldCache\nBounded LRU + mesh_epoch"]
    Cache --> Mesher["Rust map-mesh\nGreedy + Border Culling + LOD 0..4"]
    Mesher -- "Pinned Native Ptr\nNativeMeshUploader" --> GL["ChunkVramManager\nGL15C.nglBufferData (Zero-Copy)"]
    GL --> Screen["WorldMap3dScreen (M)\nGlStateGuard + GLSL 150 + MapCamera"]
```

---

## Core Engineering Pillars

### 1. Event-Driven Tick-Budgeted Chunk Ingestion (`LoadedChunkExtractor`)
- Hooks `ClientChunkEvents.CHUNK_LOAD` and `ClientChunkEvents.CHUNK_UNLOAD` to maintain a priority set of unsynced loaded chunks without scanning the world from scratch every frame.
- On `CHUNK_UNLOAD`, pending chunks are dropped immediately (avoiding wasted extraction during fast flight) and removed from the native cache via `rm3d_remove_chunk`.
- `tick()` drains at most **`MAX_CHUNKS_PER_TICK = 4`** nearest chunks per client tick into a single compact `RM3B` binary batch, preventing FPS spikes on world join or fast travel.

### 2. Zero-Copy Native-to-GPU Mesh Upload (`FfmNativeBridge` → `LwjglGlMeshBackend`)
- `FfmNativeBridge.uploadChunkMesh` pins the `Rm3dMesh*` handle (backed in Rust by zero-copy `Arc<[u8]>`) and passes the raw native pointers (`MemorySegment#address()`) directly to `NativeMeshUploader` before freeing the handle in `finally`.
- `LwjglGlMeshBackend` invokes `GL15C.nglBufferData(target, byteLen, nativeAddr, GL_STATIC_DRAW)` straight from native memory into GPU VRAM — **zero** intermediate `byte[]` or `ByteBuffer` objects on the Java heap.

### 3. Strict VRAM Lifecycle (`ChunkVramManager`)
- Every cached chunk in `map-core::WorldCache` carries a monotonic `mesh_epoch: u64` bumped whenever its own surface or any of its 4 cardinal neighbours changes.
- On each rendered frame, `ChunkVramManager` compares its resident VRAM table against `rm3d_copy_resident_chunks`:
  - **Evicted or unloaded chunks:** VAO, VBO, and EBO are deleted immediately.
  - **Epoch rebuild or LOD transition:** Re-specifies the existing VAO/VBO/EBO in-place via `reupload` (or deletes them if the chunk became all-void), capped at `24` uploads/frame ordered nearest-to-camera first.
  - **Dimension change, world disconnect, or shutdown:** `releaseChunkMeshes()` / `close()` frees 100% of chunk and player-marker GL objects.

### 4. OpenGL State Hygiene & Camera-Relative Precision (`GlStateGuard`, `MapCamera`)
- `WorldMap3dScreen` flushes `GuiGraphics` batches before entering `GlStateGuard`, which snapshots and restores program, VAO, `GL_ARRAY_BUFFER`, active texture, viewport, scissor box/cap, depth test/mask/func, face culling/mode/front-face, and separate RGB/Alpha blend functions in `try-with-resources`.
- `MapCamera` keeps the camera target in `double` precision and builds matrices in **camera-centered space** (`eye = (0, 0, 0)`), computing each chunk's `(chunkMin - eyeWorld)` offset in `double` before casting to `float` so rendering stays sub-millimetre accurate even at `±30,000,000`.
