package io.github.pochemuaugust.rustmap3d.bridge;

import java.util.Optional;

/**
 * Java 21-compatible interface over the Rust C-ABI core ({@code map-ffi}).
 *
 * <p>The concrete FFM implementation lives in the {@code ffm} source set (compiled with
 * {@code --release 22}) and is loaded reflectively only when the game runs on Java 22+.
 * Instances own a single native {@code Rm3dContext} and are not thread-safe; callers must
 * synchronize external access or confine an instance to one thread (e.g. the render/client thread).
 */
public interface NativeBridge extends AutoCloseable {
    /** Expected C-ABI version exported by {@code rm3d_abi_version()}. */
    int EXPECTED_ABI_VERSION = 2;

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
     *
     * @throws NativeBridgeException if any coordinate is non-finite, out of bounds, or the
     *                               dimension id is invalid
     */
    PlayerInfo updatePlayer(double x, double y, double z, float yaw, float pitch, int dimensionId);

    /**
     * Ingests a compact {@code RM3B} v1 binary chunk batch produced by {@link ChunkBatchWriter}
     * in a single FFI call, returning the number of ingested chunks.
     */
    int ingestChunks(byte[] batchPacket);

    /**
     * Builds (or retrieves from the native mesh cache) the 3D surface mesh for
     * {@code (dimensionId, chunkX, chunkZ)} at {@code lod} ({@code 0..4}), or returns
     * {@link Optional#empty()} if that chunk has not been ingested.
     */
    Optional<MeshPayload> buildChunkMesh(int dimensionId, int chunkX, int chunkZ, int lod);

    /** Queries current chunk and mesh cache counters from the native context. */
    CacheStats cacheStats();

    /** Drops all cached chunks and meshes in the native context (e.g. on world disconnect). */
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
