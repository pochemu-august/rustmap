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
 * Manages the exact GPU buffer lifecycle of 3D chunk surface meshes and the 3D player marker.
 *
 * <p>Guarantees:
 * <ul>
 *   <li><b>Bounded 3D window:</b> Even when speculative 2D radius is huge (e.g. 128 chunks), 3D
 *       VRAM stays bounded to {@code maxChunkRadius3d} chunks around the camera focus so GPU
 *       memory never explodes.</li>
 *   <li><b>Rebuild in-place:</b> When a chunk's {@code meshEpoch} or target {@code lod} changes,
 *       its GPU buffers are updated in-place or cleanly replaced.</li>
 *   <li><b>Eviction &amp; out-of-range cleanup:</b> Any chunk absent from Rust's resident list or
 *       outside the 3D window has its GPU buffers closed immediately on the next sync pass.</li>
 *   <li><b>Dimension switch &amp; disconnect cleanup:</b> Switching dimensions or calling
 *       {@link #releaseChunkMeshes()} / {@link #close()} frees 100% of allocated GPU buffers.</li>
 * </ul>
 */
public final class ChunkVramManager implements AutoCloseable {
    /** Default cap on GPU mesh uploads per rendered frame to avoid frame-time spikes. */
    public static final int DEFAULT_MAX_UPLOADS_PER_FRAME = 24;
    /** Default 3D chunk radius around the camera target (in chunks, Chebyshev distance). */
    public static final int DEFAULT_3D_CHUNK_RADIUS = 48;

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
     * Synchronizes VRAM buffers with the native core's resident chunks for {@code dimensionId}
     * within {@link #DEFAULT_3D_CHUNK_RADIUS}.
     */
    public int syncFrame(
            NativeBridge bridge,
            int dimensionId,
            double focusBlockX,
            double focusBlockZ,
            IntBinaryOperator lodSelector,
            int maxUploadsPerFrame
    ) {
        return syncFrame(
                bridge,
                dimensionId,
                focusBlockX,
                focusBlockZ,
                lodSelector,
                maxUploadsPerFrame,
                DEFAULT_3D_CHUNK_RADIUS
        );
    }

    /**
     * Synchronizes VRAM buffers with the native core's resident chunks for {@code dimensionId}
     * within {@code maxChunkRadius3d} chunks of {@code (focusBlockX, focusBlockZ)}.
     */
    public int syncFrame(
            NativeBridge bridge,
            int dimensionId,
            double focusBlockX,
            double focusBlockZ,
            IntBinaryOperator lodSelector,
            int maxUploadsPerFrame,
            int maxChunkRadius3d
    ) {
        Objects.requireNonNull(bridge, "bridge");
        Objects.requireNonNull(lodSelector, "lodSelector");

        if (dimensionId != this.activeDimensionId) {
            releaseChunkMeshes();
            this.activeDimensionId = dimensionId;
        }

        int focusCx = ((int) Math.floor(focusBlockX)) >> 4;
        int focusCz = ((int) Math.floor(focusBlockZ)) >> 4;

        List<ResidentChunkMeta> resident = bridge.listResidentChunks(dimensionId);
        List<ResidentChunkMeta> inRange = new ArrayList<>(Math.min(resident.size(), 4096));
        Set<Long> inRangeKeys = new HashSet<>(Math.min(resident.size() * 2, 8192));
        for (ResidentChunkMeta meta : resident) {
            int dx = Math.abs(meta.chunkX() - focusCx);
            int dz = Math.abs(meta.chunkZ() - focusCz);
            if (Math.max(dx, dz) <= maxChunkRadius3d) {
                inRange.add(meta);
                inRangeKeys.add(meta.packedPos());
            }
        }

        // 1. Delete GPU buffers of any chunks evicted from Rust or outside the 3D view window.
        Iterator<Map.Entry<Long, ChunkDrawEntry>> it = this.entries.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<Long, ChunkDrawEntry> mapEntry = it.next();
            if (!inRangeKeys.contains(mapEntry.getKey())) {
                ChunkDrawEntry stale = mapEntry.getValue();
                if (stale.handle() != null) {
                    this.backend.delete(stale.handle());
                }
                it.remove();
            }
        }

        // 2. Collect missing, epoch-invalidated, or LOD-changed chunks within the 3D window.
        record WorkItem(ResidentChunkMeta meta, int desiredLod, double distSq) {
        }
        List<WorkItem> work = new ArrayList<>();
        for (ResidentChunkMeta meta : inRange) {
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
                    (vBuf, vCount, iBuf, iCount) -> {
                        GpuMeshHandle updatedHandle;
                        if (iCount <= 0 || vCount <= 0) {
                            if (prev != null && prev.handle() != null) {
                                this.backend.delete(prev.handle());
                            }
                            updatedHandle = null;
                        } else if (prev != null && prev.handle() != null) {
                            updatedHandle = this.backend.reupload(
                                    prev.handle(), vBuf, vCount, iBuf, iCount);
                        } else {
                            updatedHandle = this.backend.createAndUpload(
                                    vBuf, vCount, iBuf, iCount);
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
        bridge.uploadPlayerMarkerMesh((vBuf, vCount, iBuf, iCount) -> {
            if (vCount > 0 && iCount > 0) {
                this.playerMarkerHandle = this.backend.createAndUpload(vBuf, vCount, iBuf, iCount);
            }
        });
        return this.playerMarkerHandle;
    }

    /** Unmodifiable view of all synchronized chunk entries for the active dimension. */
    public Collection<ChunkDrawEntry> chunkEntries() {
        return Collections.unmodifiableCollection(this.entries.values());
    }

    /** Number of non-empty chunk meshes currently resident in VRAM. */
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

    /** Deletes all chunk GPU buffers (used on dimension change and world disconnect). */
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
