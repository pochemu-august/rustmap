package io.github.pochemuaugust.rustmap.bridge;

/**
 * Snapshot of native explored-chunk, 2D biome-tile, and background structure-worker statistics
 * ({@code RmCacheStats}, 48 bytes).
 *
 * @param cachedChunks      explored real chunks currently held in native memory
 * @param cachedTiles       pre-rendered 2D biome tiles currently held in LRU cache
 * @param tileHits          cumulative tile cache hits
 * @param tileMisses        cumulative tile cache misses
 * @param tileEvictions     cumulative LRU tile evictions
 * @param chunkEvictions    cumulative LRU real-chunk evictions
 * @param pendingTiles      tiles currently queued or crossfading on the background tile worker
 * @param pendingStructures structure tasks/rings currently queued or freshly completed in background
 */
public record CacheStats(
        int cachedChunks,
        int cachedTiles,
        long tileHits,
        long tileMisses,
        long tileEvictions,
        long chunkEvictions,
        int pendingTiles,
        int pendingStructures
) {
}
