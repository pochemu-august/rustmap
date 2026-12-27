package io.github.pochemuaugust.rustmap3d.bridge;

import java.nio.ByteBuffer;
import java.util.List;
import java.util.Optional;

/**
 * Java 25+ interface over the Rust C-ABI core ({@code map-ffi}).
 *
 * <p>Instances own a single native {@code Rm3dContext} and are not thread-safe; callers must
 * synchronize external access or confine an instance to one thread (e.g. the client/render thread).
 */
public interface NativeBridge extends AutoCloseable {
    /** Expected C-ABI version exported by {@code rm3d_abi_version()}. */
    int EXPECTED_ABI_VERSION = 4;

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
     * Configures (or clears when {@code hasSeed == false}) the 64-bit world seed used for
     * speculative terrain generation. Changing the seed clears existing speculative chunks.
     */
    void setWorldSeed(boolean hasSeed, long seed);

    /**
     * Sets the speculative generation radius in chunks around the player/camera center
     * (clamped in native code to {@code 0..160}).
     */
    void setSpeculativeRadius(int radiusChunks);

    /**
     * Generates up to {@code maxNewChunks} missing speculative chunks in expanding rings around
     * {@code (centerChunkX, centerChunkZ)} in parallel via {@code rayon}.
     *
     * @return number of newly generated speculative chunks
     */
    int updateSpeculative(int dimensionId, int centerChunkX, int centerChunkZ, int maxNewChunks);

    /**
     * Renders a top-down 2D RGBA8 map image directly into {@code outRgba} (must be a direct
     * {@link ByteBuffer} with capacity at least {@code width * height * 4} bytes) in parallel via
     * {@code rayon}, overlaying real explored chunks seamlessly over speculative terrain.
     */
    void render2dMap(
            int dimensionId,
            double centerX,
            double centerZ,
            float blocksPerPixel,
            int width,
            int height,
            ByteBuffer outRgba
    );

    /**
     * Ingests a compact {@code RM3B} v1 binary chunk batch produced by {@link ChunkBatchWriter}
     * in a single FFI call, returning the number of ingested chunks.
     */
    int ingestChunks(byte[] batchPacket);

    /**
     * Removes a single real chunk from the native cache if present and invalidates its cardinal
     * neighbours' cached meshes.
     */
    void removeChunk(int dimensionId, int chunkX, int chunkZ);

    /**
     * Lists all chunks currently resident in the native cache (real + speculative) for
     * {@code dimensionId} together with their monotonic {@code meshEpoch}.
     */
    List<ResidentChunkMeta> listResidentChunks(int dimensionId);

    /**
     * Zero-copy GPU upload path: builds (or hits cached) 3D surface mesh for
     * {@code (dimensionId, chunkX, chunkZ)} at {@code lod} ({@code 0..4}), passes direct native
     * {@link ByteBuffer} views to {@code uploader}, and releases the native mesh handle immediately.
     *
     * @return {@code true} if the chunk exists in cache and {@code uploader} was invoked,
     *         {@code false} if the chunk is not cached
     */
    boolean uploadChunkMesh(
            int dimensionId,
            int chunkX,
            int chunkZ,
            int lod,
            NativeMeshUploader uploader
    );

    /**
     * Zero-copy GPU upload path for the static 3D directional player marker mesh.
     */
    void uploadPlayerMarkerMesh(NativeMeshUploader uploader);

    /**
     * Builds (or retrieves from the native mesh cache) the 3D surface mesh copied into Java arrays
     * (convenience method for diagnostics and unit tests).
     */
    Optional<MeshPayload> buildChunkMesh(int dimensionId, int chunkX, int chunkZ, int lod);

    /** Queries current chunk, speculative, and mesh cache counters from the native context. */
    CacheStats cacheStats();

    /** Drops all cached real/speculative chunks and meshes in the native context. */
    void clearCache();

    /**
     * Requests a formatted UTF-8 summary of the last {@link #updatePlayer} call from Rust,
     * exercising paired native buffer allocation and deallocation.
     */
    Optional<String> describeContext();

    /** Releases the native {@code Rm3dContext} and unloads the library arena if owned. */
    @Override
    void close();
}
