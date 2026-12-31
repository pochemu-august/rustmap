package io.github.pochemuaugust.rustmap.bridge;

import java.nio.ByteBuffer;
import java.util.List;
import java.util.Optional;

/**
 * Java 25+ interface over the Rust 2D seed-map C-ABI v11 core ({@code map-ffi}).
 */
public interface NativeBridge extends AutoCloseable {
    /** Expected C-ABI version exported by {@code rm_abi_version()}. */
    int EXPECTED_ABI_VERSION = 12;

    /** Overlay flag bit 0: render explored real chunks on top of the biome seed map. */
    int OVERLAY_REAL_CHUNKS = 1 << 0;
    /** Overlay flag bit 1: render Xaero-style 16x16 chunk grid and 512x512 region borders. */
    int OVERLAY_CHUNK_GRID = 1 << 1;
    /** Overlay flag bit 2: highlight Overworld slime chunks. */
    int OVERLAY_SLIME_CHUNKS = 1 << 2;
    /** Overlay flag bit 3: render realistic Top-Down Terrain View instead of flat biome colors. */
    int OVERLAY_TERRAIN_VIEW = 1 << 3;

    /** Returned by {@link #dimensionFromKey(String)} for an unrecognised registry key. */
    int DIMENSION_UNKNOWN = -1;

    /** ABI version reported by the loaded native library. */
    int abiVersion();

    /** Number of native heap objects currently owned across the FFI boundary (leak diagnostics). */
    long liveObjects();

    /**
     * Resolves a Minecraft dimension registry key (e.g. {@code "minecraft:the_nether"}) to its
     * stable FFI dimension id, or {@link #DIMENSION_UNKNOWN} if unknown.
     */
    int dimensionFromKey(String registryKey);

    /**
     * Sends the current player pose to the Rust context and returns the derived spatial summary.
     */
    PlayerInfo updatePlayer(double x, double y, double z, float yaw, float pitch, int dimensionId);

    /**
     * Configures (or clears when {@code hasSeed == false}) the 64-bit world seed used for exact
     * vanilla Minecraft 26.4.1 biome generation. Changing the seed clears cached 2D tiles.
     */
    void setWorldSeed(boolean hasSeed, long seed);

    /**
     * Samples the exact vanilla biome path (e.g. {@code "cherry_grove"}, {@code "plains"}) at
     * {@code (dimensionId, blockX, blockZ)}, or {@link Optional#empty()} if no seed is set.
     */
    Optional<String> sampleBiomeName(int dimensionId, int blockX, int blockZ);

    /**
     * Finds vanilla structure placements matching {@code enabledMask} inside the given block
     * rectangle using fair per-kind quotas and center-out scanning.
     */
    List<StructurePin> findStructures(
            int dimensionId,
            int minBlockX,
            int maxBlockX,
            int minBlockZ,
            int maxBlockZ,
            int enabledMask,
            int maxResults
    );

    /**
     * Finds the nearest structure matching {@code enabledMask} within {@code maxRadiusBlocks}
     * of {@code (centerX, centerZ)}.
     */
    Optional<StructurePin> findNearestStructure(
            int dimensionId,
            int centerX,
            int centerZ,
            int enabledMask,
            int maxRadiusBlocks
    );

    /**
     * Estimates the Overworld world spawn point {@code [blockX, blockZ]} from the active seed
     * using the {@code cubiomes} fitness + dry-land algorithm.
     */
    Optional<int[]> estimateWorldSpawn();

    /**
     * Finds the nearest block matching {@code biomeName} (e.g. {@code "cherry_grove"}) within
     * {@code maxRadiusBlocks} of {@code (centerX, centerZ)}, returning {@code [blockX, blockZ]}.
     */
    Optional<int[]> findNearestBiome(
            int dimensionId,
            int centerX,
            int centerZ,
            String biomeName,
            int maxRadiusBlocks
    );

    /**
     * Renders the infinite tiled 2D map ({@code ±30,000,000}) directly into {@code outRgba}
     * (must be a direct {@link ByteBuffer} of at least {@code width * height * 4} bytes) in
     * parallel via {@code rayon}, applying {@code overlayFlags} ({@link #OVERLAY_REAL_CHUNKS},
     * {@link #OVERLAY_CHUNK_GRID}, {@link #OVERLAY_SLIME_CHUNKS}).
     */
    void render2dMap(
            int dimensionId,
            double centerX,
            double centerZ,
            float blocksPerPixel,
            int width,
            int height,
            int overlayFlags,
            ByteBuffer outRgba
    );

    /**
     * Ingests a compact {@code RM3B} v1 binary chunk batch produced by {@link ChunkBatchWriter}
     * in a single FFI call, returning the number of ingested chunks.
     */
    int ingestChunks(byte[] batchPacket);

    /** Removes a single real chunk from the native cache if present. */
    void removeChunk(int dimensionId, int chunkX, int chunkZ);

    /** Queries current explored-chunk and 2D-tile cache statistics. */
    CacheStats cacheStats();

    /** Drops all cached real chunks and 2D biome tiles in the native context. */
    void clearCache();

    /** Requests a formatted UTF-8 summary of the last {@link #updatePlayer} call from Rust. */
    Optional<String> describeContext();

    /** Releases the native {@code RmContext} and per-instance scratch arena. */
    @Override
    void close();
}
