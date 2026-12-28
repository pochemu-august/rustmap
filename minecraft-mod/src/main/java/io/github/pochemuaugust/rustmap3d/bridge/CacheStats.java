package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Snapshot of native explored-chunk and 2D biome-tile cache statistics ({@code Rm3dCacheStats}).
 *
 * @param cachedChunks   explored real chunks currently held in native memory
 * @param cachedTiles    pre-rendered 2D biome tiles currently held in LRU cache
 * @param tileHits       cumulative tile cache hits
 * @param tileMisses     cumulative tile cache misses
 * @param tileEvictions  cumulative LRU tile evictions
 * @param chunkEvictions cumulative LRU real-chunk evictions
 */
public record CacheStats(
        int cachedChunks,
        int cachedTiles,
        long tileHits,
        long tileMisses,
        long tileEvictions,
        long chunkEvictions
) {
}
