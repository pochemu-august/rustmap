package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Snapshot of native chunk, speculative, and mesh cache statistics ({@code Rm3dCacheStats}).
 *
 * @param chunkHits         successful real-chunk surface lookups
 * @param chunkMisses       failed real-chunk surface lookups
 * @param chunkEvictions    real chunks evicted due to LRU capacity cap
 * @param meshHits          mesh builds served directly from cached buffers
 * @param meshMisses        mesh builds computed by the 3D surface mesher
 * @param cachedChunks      real explored chunks currently held in native memory
 * @param dirtyChunks       real chunks currently marked dirty (pending mesh rebuild)
 * @param cachedMeshes      built {@code (dimension, chunk, lod)} meshes currently cached
 * @param speculativeChunks speculative seed-generated chunks currently cached in native memory
 */
public record CacheStats(
        long chunkHits,
        long chunkMisses,
        long chunkEvictions,
        long meshHits,
        long meshMisses,
        int cachedChunks,
        int dirtyChunks,
        int cachedMeshes,
        int speculativeChunks
) {
}
