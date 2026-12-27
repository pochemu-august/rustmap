package io.github.pochemuaugust.rustmap3d.client.render;

import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.ResidentChunkMeta;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.function.IntBinaryOperator;

/**
 * Manages the exact VRAM lifecycle (VAO/VBO/EBO) of chunk surface meshes and the 3D player marker.
 *
 * <p>Guarantees:
 * <ul>
 *   <li><b>Rebuild in-place:</b> When a chunk's {@code meshEpoch} or target {@code lod} changes,
 *       its existing VAO/VBO/EBO triple is re-specified in-place (or deleted immediately if the new
 *       mesh is empty).</li>
 *   <li><b>Eviction &amp; unload cleanup:</b> Any chunk absent from Rust's resident list for the
 *       current dimension has its VAO/VBO/EBO deleted on the very next sync pass.</li>
 *   <li><b>Dimension switch &amp; disconnect cleanup:</b> Switching dimensions or calling
 *       {@link #releaseChunkMeshes()} / {@link #close()} frees 100% of allocated GL buffers.</li>
 * </ul>
 */
public final class ChunkVramManager implements AutoCloseable {
    /** Default cap on GPU mesh uploads per rendered frame to avoid frame-time spikes. */
    public static final int DEFAULT_MAX_UPLOADS_PER_FRAME = 24;

    /** Drawable VRAM entry for one cached chunk. */
    public record ChunkDrawEntry(
            int chunkX,
            int chunkZ,
            int lod,
            long meshEpoch,
            GpuMeshHandle handle
    ) {
        /** Whether this chunk produced non-empty geometry in VRAM. */
        public boolean isDrawable() {
            return handle != null && handle.indexCount() > 0;
        }
    }

    private final GlMeshBackend backend;
    private final Map<Long, ChunkDrawEntry> entries = new HashMap<>();
    private GpuMeshHandle playerMarkerHandle;
    private int activeDimensionId = Integer.MIN_VALUE;

    public ChunkVramManager(GlMeshBackend backend) {
        this.backend = Objects.requireNonNull(backend, "backend");
    }

    /**
     * Synchronizes VRAM buffers with the native core's resident chunks for {@code dimensionId}.
     *
     * @param dimensionId        active FFI dimension id ({@code 0..2})
     * @param focusBlockX        camera target X (used to upload nearest chunks first)
     * @param focusBlockZ        camera target Z (used to upload nearest chunks first)
     * @param lodSelector        maps {@code (chunkX, chunkZ) -> lod (0..4)}
     * @param maxUploadsPerFrame maximum native mesh builds/uploads performed in this frame
     * @return number of chunk meshes uploaded or updated during this call
     */
    public int syncFrame(
            NativeBridge bridge,
            int dimensionId,
            double focusBlockX,
            double focusBlockZ,
            IntBinaryOperator lodSelector,
            int maxUploadsPerFrame
    ) {
        Objects.requireNonNull(bridge, "bridge");
        Objects.requireNonNull(lodSelector, "lodSelector");

        if (dimensionId != this.activeDimensionId) {
            releaseChunkMeshes();
            this.activeDimensionId = dimensionId;
        }

        List<ResidentChunkMeta> resident = bridge.listResidentChunks(dimensionId);
        Set<Long> residentKeys = new HashSet<>(resident.size() * 2);
        for (ResidentChunkMeta meta : resident) {
            residentKeys.add(meta.packedPos());
        }

        // 1. Delete VRAM buffers of any chunks evicted from Rust's LRU cache or unloaded.
        Iterator<Map.Entry<Long, ChunkDrawEntry>> it = this.entries.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<Long, ChunkDrawEntry> mapEntry = it.next();
            if (!residentKeys.contains(mapEntry.getKey())) {
                ChunkDrawEntry stale = mapEntry.getValue();
                if (stale.handle() != null) {
                    this.backend.delete(stale.handle());
                }
                it.remove();
            }
        }

        // 2. Collect missing, epoch-invalidated, or LOD-changed chunks.
        record WorkItem(ResidentChunkMeta meta, int desiredLod, double distSq) {
        }
        List<WorkItem> work = new ArrayList<>();
        for (ResidentChunkMeta meta : resident) {
            int desiredLod = lodSelector.applyAsInt(meta.chunkX(), meta.chunkZ());
            ChunkDrawEntry existing = this.entries.get(meta.packedPos());
            if (existing != null
                    && existing.meshEpoch() == meta.meshEpoch()
                    && existing.lod() == desiredLod) {
                continue;
            }
            double cx = meta.chunkX() * 16.0 + 8.0 - focusBlockX;
            double cz = meta.chunkZ() * 16.0 + 8.0 - focusBlockZ;
            work.add(new WorkItem(meta, desiredLod, cx * cx + cz * cz));
        }

        if (work.isEmpty() || maxUploadsPerFrame <= 0) {
            return 0;
        }

        work.sort(Comparator.comparingDouble(WorkItem::distSq));

        int budget = Math.min(maxUploadsPerFrame, work.size());
        int uploaded = 0;
        for (int i = 0; i < budget; i++) {
            WorkItem item = work.get(i);
            ResidentChunkMeta meta = item.meta();
            long key = meta.packedPos();
            ChunkDrawEntry prev = this.entries.get(key);

            boolean ok = bridge.uploadChunkMesh(
                    dimensionId,
                    meta.chunkX(),
                    meta.chunkZ(),
                    item.desiredLod(),
                    (vAddr, vLen, vCount, iAddr, iLen, iCount) -> {
                        GpuMeshHandle updatedHandle;
                        if (iCount <= 0 || vCount <= 0) {
                            if (prev != null && prev.handle() != null) {
                                this.backend.delete(prev.handle());
                            }
                            updatedHandle = null;
                        } else if (prev != null && prev.handle() != null) {
                            updatedHandle = this.backend.reupload(
                                    prev.handle(), vAddr, vLen, vCount, iAddr, iLen, iCount);
                        } else {
                            updatedHandle = this.backend.createAndUpload(
                                    vAddr, vLen, vCount, iAddr, iLen, iCount);
                        }
                        this.entries.put(key, new ChunkDrawEntry(
                                meta.chunkX(),
                                meta.chunkZ(),
                                item.desiredLod(),
                                meta.meshEpoch(),
                                updatedHandle
                        ));
                    }
            );
            if (ok) {
                uploaded++;
            }
        }
        return uploaded;
    }

    /** Lazily uploads (once) and returns the GPU handle for the 3D directional player marker. */
    public GpuMeshHandle ensurePlayerMarker(NativeBridge bridge) {
        if (this.playerMarkerHandle != null) {
            return this.playerMarkerHandle;
        }
        bridge.uploadPlayerMarkerMesh((vAddr, vLen, vCount, iAddr, iLen, iCount) -> {
            if (vCount > 0 && iCount > 0) {
                this.playerMarkerHandle = this.backend.createAndUpload(
                        vAddr, vLen, vCount, iAddr, iLen, iCount);
            }
        });
        return this.playerMarkerHandle;
    }

    /** Unmodifiable view of all synchronized chunk entries for the active dimension. */
    public Collection<ChunkDrawEntry> chunkEntries() {
        return Collections.unmodifiableCollection(this.entries.values());
    }

    /** Number of non-empty chunk VAOs currently resident in VRAM. */
    public int drawableChunkCount() {
        int count = 0;
        for (ChunkDrawEntry entry : this.entries.values()) {
            if (entry.isDrawable()) {
                count++;
            }
        }
        return count;
    }

    /** Total triangles across all currently drawable chunk meshes in VRAM. */
    public long totalTriangles() {
        long tris = 0L;
        for (ChunkDrawEntry entry : this.entries.values()) {
            if (entry.isDrawable()) {
                tris += entry.handle().indexCount() / 3;
            }
        }
        return tris;
    }

    /** Deletes all chunk VAOs/VBOs/EBOs (used on dimension change and world disconnect). */
    public void releaseChunkMeshes() {
        for (ChunkDrawEntry entry : this.entries.values()) {
            if (entry.handle() != null) {
                this.backend.delete(entry.handle());
            }
        }
        this.entries.clear();
        this.activeDimensionId = Integer.MIN_VALUE;
    }

    /** Deletes all chunk meshes and the player marker mesh from VRAM. */
    @Override
    public void close() {
        releaseChunkMeshes();
        if (this.playerMarkerHandle != null) {
            this.backend.delete(this.playerMarkerHandle);
            this.playerMarkerHandle = null;
        }
    }
}
