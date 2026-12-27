# Обзор архитектуры

> **Языки:** [English](../en/architecture.md) | Русский

## Сквозной конвейер рендера (Фаза 2)

```mermaid
flowchart LR
    Events["ClientChunkEvents\nLOAD / UNLOAD"] --> Queue["LoadedChunkExtractor\nЛимит 4 чанка / тик"]
    Queue -- "Пачка RM3B\nrm3d_ingest_chunks" --> Cache["Rust WorldCache\nLRU + mesh_epoch"]
    Cache --> Mesher["Rust map-mesh\nGreedy + отсечение граней + LOD 0..4"]
    Mesher -- "Прямой адрес памяти\nNativeMeshUploader" --> GL["ChunkVramManager\nGL15C.nglBufferData (Zero-Copy)"]
    GL --> Screen["WorldMap3dScreen (M)\nGlStateGuard + GLSL 150 + MapCamera"]
```

---

## Ключевые инженерные решения

### 1. Плавный событийный сбор чанков с бюджетом на тик (`LoadedChunkExtractor`)
- Подписывается на `ClientChunkEvents.CHUNK_LOAD` и `ClientChunkEvents.CHUNK_UNLOAD`, формируя очередь изменённых/новых чанков без полного обхода мира в каждом кадре.
- При `CHUNK_UNLOAD` необработанные чанки мгновенно удаляются из очереди (исключая лишнюю работу при быстрых перелётах) и выгружаются из нативного кэша через `rm3d_remove_chunk`.
- Метод `tick()` извлекает **не более `MAX_CHUNKS_PER_TICK = 4`** ближайших к игроку чанков за один клиентский тик и передаёт их единым бинарным пакетом `RM3B`, исключая просадки FPS при входе в мир.

### 2. Zero-Copy загрузка геометрии в GPU (`FfmNativeBridge` → `LwjglGlMeshBackend`)
- `FfmNativeBridge.uploadChunkMesh` удерживает нативный дескриптор `Rm3dMesh*` (хранящийся в Rust в `Arc<[u8]>`) на стеке вызова и передаёт сырые нативные адреса (`MemorySegment#address()`) напрямую в `NativeMeshUploader`, гарантированно освобождая дескриптор в `finally`.
- `LwjglGlMeshBackend` вызывает `GL15C.nglBufferData(target, byteLen, nativeAddr, GL_STATIC_DRAW)` напрямую из нативной памяти Rust в VRAM видеокарты — **без промежуточных `byte[]` и `ByteBuffer`** в куче Java.

### 3. Строгий жизненный цикл VRAM (`ChunkVramManager`)
- Каждая запись в `map-core::WorldCache` хранит монотонный счётчик `mesh_epoch: u64`, увеличивающийся при изменении самого чанка или любого из 4 его соседних чанков.
- В каждом кадре `ChunkVramManager` сверяет таблицу буферов VRAM со списком `rm3d_copy_resident_chunks`:
  - **Вытесненные или выгруженные чанки:** VAO, VBO и EBO удаляются немедленно.
  - **Пересборка меша или смена LOD:** существующие VAO/VBO/EBO перезаписываются на месте через `reupload` (или удаляются, если чанк стал полностью пустым), с лимитом `24` загрузки за кадр начиная с ближайших к фокусу камеры.
  - **Смена измерения, выход из мира и закрытие клиента:** `releaseChunkMeshes()` / `close()` освобождают 100 % буферов чанков и маркера игрока.

### 4. Гигиена состояния OpenGL и точность координат (`GlStateGuard`, `MapCamera`)
- Перед входом в 3D-проход `WorldMap3dScreen` сбрасывает батчи `GuiGraphics.flush()`, после чего `GlStateGuard` сохраняет и в `try-with-resources` восстанавливает шейдерную программу, VAO, `GL_ARRAY_BUFFER`, активный текстурный юнит, `viewport`, `scissor`, параметры `depth`, `cull face` и раздельные функции `blend`.
- `MapCamera` хранит точку фокуса в `double` и строит матрицы в **системе координат относительно камеры** (`eye = (0, 0, 0)`), вычисляя смещение каждого чанка в `double` перед приведением к `float`, что полностью устраняет дрожание вершин даже на координатах `±30 000 000`.
