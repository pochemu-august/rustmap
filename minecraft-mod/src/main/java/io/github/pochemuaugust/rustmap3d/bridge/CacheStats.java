package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Snapshot of native chunk and mesh cache statistics ({@code Rm3dCacheStats}).
 *
 * @param chunkHits      successful chunk surface lookups
 * @param chunkMisses    failed chunk surface lookups
 * @param chunkEvictions chunks evicted due to LRU capacity cap
 * @param meshHits       mesh builds served directly from cached buffers
 * @param meshMisses     mesh builds computed by the 3D surface mesher
 * @param cachedChunks   chunks currently held in native memory
 * @param dirtyChunks    chunks currently marked dirty (pending mesh rebuild)
 * @param cachedMeshes   built {@code (dimension, chunk, lod)} meshes currently cached
 */
public record CacheStats(
        long chunkHits,
        long chunkMisses,
        long chunkEvictions,
        long meshHits,
        long meshMisses,
        int cachedChunks,
        int dirtyChunks,
        int cachedMeshes
) {
}
