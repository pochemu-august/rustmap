package io.github.pochemuaugust.rustmap3d.ffm;

import io.github.pochemuaugust.rustmap3d.bridge.CacheStats;
import io.github.pochemuaugust.rustmap3d.bridge.MeshPayload;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap3d.bridge.NativeMeshUploader;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap3d.bridge.ResidentChunkMeta;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.StructLayout;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Java 25+ Foreign Function &amp; Memory (FFM) implementation of {@link NativeBridge} (ABI v4).
 *
 * <p>Memory ownership rules enforced here:
 * <ul>
 *   <li>The library symbols and reusable scratch out-buffers live inside a dedicated {@link Arena}
 *       closed in {@link #close()}.</li>
 *   <li>{@code rm3d_context_new()} is paired 1:1 with {@code rm3d_context_free(ctx)} in
 *       {@link #close()} before the library arena is closed.</li>
 *   <li>Every {@code Rm3dBytes*} and {@code Rm3dMesh*} handle returned by Rust is released in a
 *       {@code finally} block via {@code rm3d_bytes_free} / {@code rm3d_mesh_free}.</li>
 * </ul>
 */
public final class FfmNativeBridge implements NativeBridge {
    private static final int STATUS_OK = 0;
    private static final int STATUS_NULL_POINTER = 1;
    private static final int STATUS_INVALID_ARGUMENT = 2;
    private static final int STATUS_UNKNOWN_DIMENSION = 3;
    private static final int STATUS_PANIC = 4;
    private static final int STATUS_CORRUPT_PAYLOAD = 5;
    private static final int DIMENSION_INVALID_INPUT = -2;

    private static final ByteBuffer EMPTY_DIRECT_BUFFER =
            ByteBuffer.allocateDirect(0).order(ByteOrder.nativeOrder());

    /**
     * Process-lifetime cache of loaded native libraries.
     *
     * <p>Because {@code rustmap3d_native} hosts a global {@code rayon} worker thread pool, calling
     * {@code FreeLibrary}/{@code dlclose} while worker threads are parked causes an access
     * violation on Windows/Linux. Keeping the library mapping in {@link Arena#global()} while
     * still freeing each {@code Rm3dContext} and per-instance scratch {@link Arena} in
     * {@link #close()} guarantees both zero leaks and crash-free shutdown.
     */
    private static final ConcurrentHashMap<Path, SymbolLookup> LOADED_LIBRARIES =
            new ConcurrentHashMap<>();

    /** Exact C layout of {@code Rm3dPlayerInfo} (56 bytes, 4-byte aligned, no padding). */
    private static final StructLayout PLAYER_INFO_LAYOUT = MemoryLayout.structLayout(
            ValueLayout.JAVA_INT.withName("block_x"),
            ValueLayout.JAVA_INT.withName("block_y"),
            ValueLayout.JAVA_INT.withName("block_z"),
            ValueLayout.JAVA_INT.withName("chunk_x"),
            ValueLayout.JAVA_INT.withName("chunk_z"),
            ValueLayout.JAVA_INT.withName("region_x"),
            ValueLayout.JAVA_INT.withName("region_z"),
            ValueLayout.JAVA_INT.withName("section_y"),
            ValueLayout.JAVA_INT.withName("facing"),
            ValueLayout.JAVA_INT.withName("dimension"),
            ValueLayout.JAVA_INT.withName("flags"),
            ValueLayout.JAVA_INT.withName("update_count"),
            ValueLayout.JAVA_FLOAT.withName("yaw"),
            ValueLayout.JAVA_FLOAT.withName("pitch")
    );

    /** Exact C layout of {@code Rm3dCacheStats} (56 bytes, 8-byte aligned, no padding). */
    private static final StructLayout CACHE_STATS_LAYOUT = MemoryLayout.structLayout(
            ValueLayout.JAVA_LONG.withName("chunk_hits"),
            ValueLayout.JAVA_LONG.withName("chunk_misses"),
            ValueLayout.JAVA_LONG.withName("chunk_evictions"),
            ValueLayout.JAVA_LONG.withName("mesh_hits"),
            ValueLayout.JAVA_LONG.withName("mesh_misses"),
            ValueLayout.JAVA_INT.withName("cached_chunks"),
            ValueLayout.JAVA_INT.withName("dirty_chunks"),
            ValueLayout.JAVA_INT.withName("cached_meshes"),
            ValueLayout.JAVA_INT.withName("speculative_chunks")
    );

    /** Exact C layout of {@code Rm3dChunkMeta} (16 bytes, 8-byte aligned, no padding). */
    private static final StructLayout CHUNK_META_LAYOUT = MemoryLayout.structLayout(
            ValueLayout.JAVA_LONG.withName("mesh_epoch"),
            ValueLayout.JAVA_INT.withName("chunk_x"),
            ValueLayout.JAVA_INT.withName("chunk_z")
    );

    private static final long CHUNK_META_STRIDE = CHUNK_META_LAYOUT.byteSize();
    private static final long OFF_CM_EPOCH = offset(CHUNK_META_LAYOUT, "mesh_epoch");
    private static final long OFF_CM_X = offset(CHUNK_META_LAYOUT, "chunk_x");
    private static final long OFF_CM_Z = offset(CHUNK_META_LAYOUT, "chunk_z");

    private static final long OFF_BLOCK_X = offset(PLAYER_INFO_LAYOUT, "block_x");
    private static final long OFF_BLOCK_Y = offset(PLAYER_INFO_LAYOUT, "block_y");
    private static final long OFF_BLOCK_Z = offset(PLAYER_INFO_LAYOUT, "block_z");
    private static final long OFF_CHUNK_X = offset(PLAYER_INFO_LAYOUT, "chunk_x");
    private static final long OFF_CHUNK_Z = offset(PLAYER_INFO_LAYOUT, "chunk_z");
    private static final long OFF_REGION_X = offset(PLAYER_INFO_LAYOUT, "region_x");
    private static final long OFF_REGION_Z = offset(PLAYER_INFO_LAYOUT, "region_z");
    private static final long OFF_SECTION_Y = offset(PLAYER_INFO_LAYOUT, "section_y");
    private static final long OFF_FACING = offset(PLAYER_INFO_LAYOUT, "facing");
    private static final long OFF_DIMENSION = offset(PLAYER_INFO_LAYOUT, "dimension");
    private static final long OFF_FLAGS = offset(PLAYER_INFO_LAYOUT, "flags");
    private static final long OFF_UPDATE_COUNT = offset(PLAYER_INFO_LAYOUT, "update_count");
    private static final long OFF_YAW = offset(PLAYER_INFO_LAYOUT, "yaw");
    private static final long OFF_PITCH = offset(PLAYER_INFO_LAYOUT, "pitch");

    private static final long OFF_CS_CHUNK_HITS = offset(CACHE_STATS_LAYOUT, "chunk_hits");
    private static final long OFF_CS_CHUNK_MISSES = offset(CACHE_STATS_LAYOUT, "chunk_misses");
    private static final long OFF_CS_CHUNK_EVICTIONS = offset(CACHE_STATS_LAYOUT, "chunk_evictions");
    private static final long OFF_CS_MESH_HITS = offset(CACHE_STATS_LAYOUT, "mesh_hits");
    private static final long OFF_CS_MESH_MISSES = offset(CACHE_STATS_LAYOUT, "mesh_misses");
    private static final long OFF_CS_CACHED_CHUNKS = offset(CACHE_STATS_LAYOUT, "cached_chunks");
    private static final long OFF_CS_DIRTY_CHUNKS = offset(CACHE_STATS_LAYOUT, "dirty_chunks");
    private static final long OFF_CS_CACHED_MESHES = offset(CACHE_STATS_LAYOUT, "cached_meshes");
    private static final long OFF_CS_SPEC_CHUNKS = offset(CACHE_STATS_LAYOUT, "speculative_chunks");

    static {
        if (PLAYER_INFO_LAYOUT.byteSize() != 56L) {
            throw new AssertionError("Rm3dPlayerInfo size mismatch: " + PLAYER_INFO_LAYOUT.byteSize());
        }
        if (CACHE_STATS_LAYOUT.byteSize() != 56L) {
            throw new AssertionError("Rm3dCacheStats size mismatch: " + CACHE_STATS_LAYOUT.byteSize());
        }
        if (CHUNK_META_STRIDE != 16L) {
            throw new AssertionError("Rm3dChunkMeta size mismatch: " + CHUNK_META_STRIDE);
        }
    }

    private final Arena arena;
    private final MemorySegment outPlayerInfo;
    private final MemorySegment outCacheStats;
    private final MemorySegment outU32;
    private final MethodHandle fnAbiVersion;
    private final MethodHandle fnLiveObjects;
    private final MethodHandle fnContextFree;
    private final MethodHandle fnPlayerUpdate;
    private final MethodHandle fnDimensionFromKey;
    private final MethodHandle fnSetWorldSeed;
    private final MethodHandle fnSetSpeculativeRadius;
    private final MethodHandle fnUpdateSpeculative;
    private final MethodHandle fnRender2dMap;
    private final MethodHandle fnContextDescribe;
    private final MethodHandle fnBytesPtr;
    private final MethodHandle fnBytesLen;
    private final MethodHandle fnBytesFree;
    private final MethodHandle fnIngestChunks;
    private final MethodHandle fnRemoveChunk;
    private final MethodHandle fnResidentChunkCount;
    private final MethodHandle fnCopyResidentChunks;
    private final MethodHandle fnCacheStats;
    private final MethodHandle fnCacheClear;
    private final MethodHandle fnBuildChunkMesh;
    private final MethodHandle fnBuildPlayerMarker;
    private final MethodHandle fnMeshVertexPtr;
    private final MethodHandle fnMeshVertexBytesLen;
    private final MethodHandle fnMeshVertexCount;
    private final MethodHandle fnMeshIndexPtr;
    private final MethodHandle fnMeshIndexBytesLen;
    private final MethodHandle fnMeshIndexCount;
    private final MethodHandle fnMeshFree;

    private MemorySegment context;
    private final int abiVersion;
    private boolean closed;

    @SuppressWarnings("restricted")
    public FfmNativeBridge(Path libraryPath) {
        Objects.requireNonNull(libraryPath, "libraryPath");
        if (ValueLayout.ADDRESS.byteSize() != 8L) {
            throw new NativeBridgeException("Only 64-bit platforms are supported by RustMap3D.");
        }

        Arena initArena = Arena.ofShared();
        MemorySegment initCtx = MemorySegment.NULL;
        MethodHandle contextFreeHandle = null;
        boolean success = false;
        try {
            Linker linker = Linker.nativeLinker();
            Path canonicalPath = libraryPath.toAbsolutePath().normalize();
            SymbolLookup lookup = LOADED_LIBRARIES.computeIfAbsent(canonicalPath, FfmNativeBridge::loadLibraryGlobal);

            this.fnAbiVersion = downcall(linker, lookup, "rm3d_abi_version",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT));
            this.fnLiveObjects = downcall(linker, lookup, "rm3d_live_objects",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG));
            MethodHandle fnContextNew = downcall(linker, lookup, "rm3d_context_new",
                    FunctionDescriptor.of(ValueLayout.ADDRESS));
            contextFreeHandle = downcall(linker, lookup, "rm3d_context_free",
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));
            this.fnContextFree = contextFreeHandle;
            this.fnPlayerUpdate = downcall(linker, lookup, "rm3d_player_update",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_FLOAT,
                            ValueLayout.JAVA_FLOAT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS
                    ));
            this.fnDimensionFromKey = downcall(linker, lookup, "rm3d_dimension_from_key",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnSetWorldSeed = downcall(linker, lookup, "rm3d_set_world_seed",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_BYTE,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnSetSpeculativeRadius = downcall(linker, lookup, "rm3d_set_speculative_radius",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT
                    ));
            this.fnUpdateSpeculative = downcall(linker, lookup, "rm3d_update_speculative",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS
                    ));
            this.fnRender2dMap = downcall(linker, lookup, "rm3d_render_2d_map",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_FLOAT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnContextDescribe = downcall(linker, lookup, "rm3d_context_describe",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesPtr = downcall(linker, lookup, "rm3d_bytes_ptr",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesLen = downcall(linker, lookup, "rm3d_bytes_len",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG, ValueLayout.ADDRESS));
            this.fnBytesFree = downcall(linker, lookup, "rm3d_bytes_free",
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));

            this.fnIngestChunks = downcall(linker, lookup, "rm3d_ingest_chunks",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG,
                            ValueLayout.ADDRESS
                    ));
            this.fnRemoveChunk = downcall(linker, lookup, "rm3d_remove_chunk",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT
                    ));
            this.fnResidentChunkCount = downcall(linker, lookup, "rm3d_resident_chunk_count",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT
                    ));
            this.fnCopyResidentChunks = downcall(linker, lookup, "rm3d_copy_resident_chunks",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS
                    ));
            this.fnCacheStats = downcall(linker, lookup, "rm3d_cache_stats",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS
                    ));
            this.fnCacheClear = downcall(linker, lookup, "rm3d_cache_clear",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS));
            this.fnBuildChunkMesh = downcall(linker, lookup, "rm3d_build_chunk_mesh",
                    FunctionDescriptor.of(
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_BYTE
                    ));
            this.fnBuildPlayerMarker = downcall(linker, lookup, "rm3d_build_player_marker",
                    FunctionDescriptor.of(ValueLayout.ADDRESS));
            this.fnMeshVertexPtr = downcall(linker, lookup, "rm3d_mesh_vertex_ptr",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnMeshVertexBytesLen = downcall(linker, lookup, "rm3d_mesh_vertex_bytes_len",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG, ValueLayout.ADDRESS));
            this.fnMeshVertexCount = downcall(linker, lookup, "rm3d_mesh_vertex_count",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS));
            this.fnMeshIndexPtr = downcall(linker, lookup, "rm3d_mesh_index_ptr",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnMeshIndexBytesLen = downcall(linker, lookup, "rm3d_mesh_index_bytes_len",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG, ValueLayout.ADDRESS));
            this.fnMeshIndexCount = downcall(linker, lookup, "rm3d_mesh_index_count",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS));
            this.fnMeshFree = downcall(linker, lookup, "rm3d_mesh_free",
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));

            this.abiVersion = invokeAbiVersion(this.fnAbiVersion);
            if (this.abiVersion != EXPECTED_ABI_VERSION) {
                throw new NativeBridgeException(
                        "Native ABI version mismatch: expected " + EXPECTED_ABI_VERSION
                                + ", got " + this.abiVersion);
            }

            initCtx = invokeContextNew(fnContextNew);
            if (initCtx.equals(MemorySegment.NULL)) {
                throw new NativeBridgeException("rm3d_context_new returned NULL");
            }

            this.outPlayerInfo = initArena.allocate(PLAYER_INFO_LAYOUT);
            this.outCacheStats = initArena.allocate(CACHE_STATS_LAYOUT);
            this.outU32 = initArena.allocate(ValueLayout.JAVA_INT);
            this.arena = initArena;
            this.context = initCtx;
            success = true;
        } finally {
            if (!success) {
                if (!initCtx.equals(MemorySegment.NULL) && contextFreeHandle != null) {
                    try {
                        contextFreeHandle.invokeExact(initCtx);
                    } catch (Throwable ignored) {
                        // Best-effort cleanup before propagating the initialization failure.
                    }
                }
                initArena.close();
            }
        }
    }

    @Override
    public int abiVersion() {
        ensureOpen();
        return this.abiVersion;
    }

    @Override
    public long liveObjects() {
        ensureOpen();
        try {
            return (long) this.fnLiveObjects.invokeExact();
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_live_objects invocation failed", t);
        }
    }

    @Override
    public int dimensionFromKey(String registryKey) {
        Objects.requireNonNull(registryKey, "registryKey");
        ensureOpen();
        byte[] utf8 = registryKey.getBytes(StandardCharsets.UTF_8);
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment keySeg = utf8.length == 0
                    ? callArena.allocate(1L)
                    : callArena.allocateFrom(ValueLayout.JAVA_BYTE, utf8);
            int result = (int) this.fnDimensionFromKey.invokeExact(keySeg, (long) utf8.length);
            if (result == DIMENSION_INVALID_INPUT) {
                throw new NativeBridgeException("Native core rejected dimension key encoding");
            }
            return result;
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_dimension_from_key invocation failed", t);
        }
    }

    @Override
    public PlayerInfo updatePlayer(
            double x,
            double y,
            double z,
            float yaw,
            float pitch,
            int dimensionId
    ) {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnPlayerUpdate.invokeExact(
                    this.context,
                    x,
                    y,
                    z,
                    yaw,
                    pitch,
                    dimensionId,
                    this.outPlayerInfo
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_player_update invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_player_update", status);
        }
        MemorySegment s = this.outPlayerInfo;
        return new PlayerInfo(
                s.get(ValueLayout.JAVA_INT, OFF_BLOCK_X),
                s.get(ValueLayout.JAVA_INT, OFF_BLOCK_Y),
                s.get(ValueLayout.JAVA_INT, OFF_BLOCK_Z),
                s.get(ValueLayout.JAVA_INT, OFF_CHUNK_X),
                s.get(ValueLayout.JAVA_INT, OFF_CHUNK_Z),
                s.get(ValueLayout.JAVA_INT, OFF_REGION_X),
                s.get(ValueLayout.JAVA_INT, OFF_REGION_Z),
                s.get(ValueLayout.JAVA_INT, OFF_SECTION_Y),
                s.get(ValueLayout.JAVA_INT, OFF_FACING),
                s.get(ValueLayout.JAVA_INT, OFF_DIMENSION),
                s.get(ValueLayout.JAVA_INT, OFF_FLAGS),
                Integer.toUnsignedLong(s.get(ValueLayout.JAVA_INT, OFF_UPDATE_COUNT)),
                s.get(ValueLayout.JAVA_FLOAT, OFF_YAW),
                s.get(ValueLayout.JAVA_FLOAT, OFF_PITCH)
        );
    }

    @Override
    public void setWorldSeed(boolean hasSeed, long seed) {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnSetWorldSeed.invokeExact(
                    this.context,
                    (byte) (hasSeed ? 1 : 0),
                    seed
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_set_world_seed invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_set_world_seed", status);
        }
    }

    @Override
    public void setSpeculativeRadius(int radiusChunks) {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnSetSpeculativeRadius.invokeExact(
                    this.context,
                    Math.max(0, radiusChunks)
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_set_speculative_radius invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_set_speculative_radius", status);
        }
    }

    @Override
    public int updateSpeculative(int dimensionId, int centerChunkX, int centerChunkZ, int maxNewChunks) {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnUpdateSpeculative.invokeExact(
                    this.context,
                    dimensionId,
                    centerChunkX,
                    centerChunkZ,
                    Math.max(0, maxNewChunks),
                    this.outU32
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_update_speculative invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_update_speculative", status);
        }
        return this.outU32.get(ValueLayout.JAVA_INT, 0L);
    }

    @Override
    public void render2dMap(
            int dimensionId,
            double centerX,
            double centerZ,
            float blocksPerPixel,
            int width,
            int height,
            ByteBuffer outRgba
    ) {
        Objects.requireNonNull(outRgba, "outRgba");
        if (!outRgba.isDirect()) {
            throw new IllegalArgumentException("outRgba must be a direct ByteBuffer");
        }
        ensureOpen();
        MemorySegment target = MemorySegment.ofBuffer(outRgba);
        int status;
        try {
            status = (int) this.fnRender2dMap.invokeExact(
                    this.context,
                    dimensionId,
                    centerX,
                    centerZ,
                    blocksPerPixel,
                    width,
                    height,
                    target,
                    target.byteSize()
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_render_2d_map invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_render_2d_map", status);
        }
    }

    @Override
    public int ingestChunks(byte[] batchPacket) {
        Objects.requireNonNull(batchPacket, "batchPacket");
        ensureOpen();
        int status;
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment seg = batchPacket.length == 0
                    ? callArena.allocate(1L)
                    : callArena.allocateFrom(ValueLayout.JAVA_BYTE, batchPacket);
            status = (int) this.fnIngestChunks.invokeExact(
                    this.context,
                    seg,
                    (long) batchPacket.length,
                    this.outU32
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_ingest_chunks invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_ingest_chunks", status);
        }
        return this.outU32.get(ValueLayout.JAVA_INT, 0L);
    }

    @Override
    public void removeChunk(int dimensionId, int chunkX, int chunkZ) {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnRemoveChunk.invokeExact(this.context, dimensionId, chunkX, chunkZ);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_remove_chunk invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_remove_chunk", status);
        }
    }

    @Override
    public List<ResidentChunkMeta> listResidentChunks(int dimensionId) {
        ensureOpen();
        int count;
        try {
            count = (int) this.fnResidentChunkCount.invokeExact(this.context, dimensionId);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_resident_chunk_count invocation failed", t);
        }
        if (count <= 0) {
            int status;
            try {
                status = (int) this.fnCopyResidentChunks.invokeExact(
                        this.context,
                        dimensionId,
                        MemorySegment.NULL,
                        0,
                        this.outU32
                );
            } catch (Throwable t) {
                throw new NativeBridgeException("rm3d_copy_resident_chunks invocation failed", t);
            }
            if (status != STATUS_OK) {
                throw statusException("rm3d_copy_resident_chunks", status);
            }
            return List.of();
        }

        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment buf = callArena.allocate(CHUNK_META_LAYOUT, count);
            int status = (int) this.fnCopyResidentChunks.invokeExact(
                    this.context,
                    dimensionId,
                    buf,
                    count,
                    this.outU32
            );
            if (status != STATUS_OK) {
                throw statusException("rm3d_copy_resident_chunks", status);
            }
            int written = this.outU32.get(ValueLayout.JAVA_INT, 0L);
            List<ResidentChunkMeta> result = new ArrayList<>(written);
            for (int i = 0; i < written; i++) {
                long base = i * CHUNK_META_STRIDE;
                long epoch = buf.get(ValueLayout.JAVA_LONG, base + OFF_CM_EPOCH);
                int cx = buf.get(ValueLayout.JAVA_INT, base + OFF_CM_X);
                int cz = buf.get(ValueLayout.JAVA_INT, base + OFF_CM_Z);
                result.add(new ResidentChunkMeta(cx, cz, epoch));
            }
            return result;
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_copy_resident_chunks invocation failed", t);
        }
    }

    @Override
    public boolean uploadChunkMesh(
            int dimensionId,
            int chunkX,
            int chunkZ,
            int lod,
            NativeMeshUploader uploader
    ) {
        Objects.requireNonNull(uploader, "uploader");
        if (lod < 0 || lod > 4) {
            throw new NativeBridgeException("Invalid LOD level: " + lod + " (expected 0..4)");
        }
        ensureOpen();
        MemorySegment handle;
        try {
            handle = (MemorySegment) this.fnBuildChunkMesh.invokeExact(
                    this.context,
                    dimensionId,
                    chunkX,
                    chunkZ,
                    (byte) lod
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_build_chunk_mesh invocation failed", t);
        }
        if (handle.equals(MemorySegment.NULL)) {
            return false;
        }
        deliverPinnedMesh(handle, uploader);
        return true;
    }

    @Override
    public void uploadPlayerMarkerMesh(NativeMeshUploader uploader) {
        Objects.requireNonNull(uploader, "uploader");
        ensureOpen();
        MemorySegment handle;
        try {
            handle = (MemorySegment) this.fnBuildPlayerMarker.invokeExact();
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_build_player_marker invocation failed", t);
        }
        if (handle.equals(MemorySegment.NULL)) {
            throw new NativeBridgeException("rm3d_build_player_marker returned NULL");
        }
        deliverPinnedMesh(handle, uploader);
    }

    @Override
    public Optional<MeshPayload> buildChunkMesh(int dimensionId, int chunkX, int chunkZ, int lod) {
        MeshPayload[] holder = new MeshPayload[1];
        boolean present = uploadChunkMesh(
                dimensionId,
                chunkX,
                chunkZ,
                lod,
                (vBuf, vCount, iBuf, iCount) -> {
                    byte[] vBytes = new byte[vBuf.remaining()];
                    vBuf.get(vBytes);
                    byte[] iBytes = new byte[iBuf.remaining()];
                    iBuf.get(iBytes);
                    holder[0] = new MeshPayload(vCount, vBytes, iCount, iBytes);
                }
        );
        return present ? Optional.of(holder[0]) : Optional.empty();
    }

    @SuppressWarnings("restricted")
    private void deliverPinnedMesh(MemorySegment handle, NativeMeshUploader uploader) {
        try {
            int vCount = (int) this.fnMeshVertexCount.invokeExact(handle);
            long vBytesLen = (long) this.fnMeshVertexBytesLen.invokeExact(handle);
            ByteBuffer vBuf;
            if (vBytesLen > 0L) {
                MemorySegment vPtr = (MemorySegment) this.fnMeshVertexPtr.invokeExact(handle);
                // SAFETY: `vPtr` points to `vBytesLen` initialized bytes owned by `handle` until `finally`.
                vBuf = vPtr.reinterpret(vBytesLen).asByteBuffer().order(ByteOrder.nativeOrder());
            } else {
                vBuf = EMPTY_DIRECT_BUFFER.duplicate();
            }

            int iCount = (int) this.fnMeshIndexCount.invokeExact(handle);
            long iBytesLen = (long) this.fnMeshIndexBytesLen.invokeExact(handle);
            ByteBuffer iBuf;
            if (iBytesLen > 0L) {
                MemorySegment iPtr = (MemorySegment) this.fnMeshIndexPtr.invokeExact(handle);
                // SAFETY: `iPtr` points to `iBytesLen` initialized bytes owned by `handle` until `finally`.
                iBuf = iPtr.reinterpret(iBytesLen).asByteBuffer().order(ByteOrder.nativeOrder());
            } else {
                iBuf = EMPTY_DIRECT_BUFFER.duplicate();
            }

            uploader.upload(vBuf, vCount, iBuf, iCount);
        } catch (RuntimeException | Error e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("Failed to inspect Rm3dMesh buffers", t);
        } finally {
            freeMeshQuietly(handle);
        }
    }

    @Override
    public CacheStats cacheStats() {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnCacheStats.invokeExact(this.context, this.outCacheStats);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_cache_stats invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_cache_stats", status);
        }
        MemorySegment s = this.outCacheStats;
        return new CacheStats(
                s.get(ValueLayout.JAVA_LONG, OFF_CS_CHUNK_HITS),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_CHUNK_MISSES),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_CHUNK_EVICTIONS),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_MESH_HITS),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_MESH_MISSES),
                s.get(ValueLayout.JAVA_INT, OFF_CS_CACHED_CHUNKS),
                s.get(ValueLayout.JAVA_INT, OFF_CS_DIRTY_CHUNKS),
                s.get(ValueLayout.JAVA_INT, OFF_CS_CACHED_MESHES),
                s.get(ValueLayout.JAVA_INT, OFF_CS_SPEC_CHUNKS)
        );
    }

    @Override
    public void clearCache() {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnCacheClear.invokeExact(this.context);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_cache_clear invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm3d_cache_clear", status);
        }
    }

    @Override
    @SuppressWarnings("restricted")
    public Optional<String> describeContext() {
        ensureOpen();
        MemorySegment handle;
        try {
            handle = (MemorySegment) this.fnContextDescribe.invokeExact(this.context);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_context_describe invocation failed", t);
        }
        if (handle.equals(MemorySegment.NULL)) {
            return Optional.empty();
        }
        try {
            long len = (long) this.fnBytesLen.invokeExact(handle);
            if (len == 0L) {
                return Optional.of("");
            }
            MemorySegment ptr = (MemorySegment) this.fnBytesPtr.invokeExact(handle);
            // SAFETY: `ptr` points to `len` initialized bytes owned by `handle` until `freeBytesQuietly` in finally.
            byte[] bytes = ptr.reinterpret(len).toArray(ValueLayout.JAVA_BYTE);
            return Optional.of(new String(bytes, StandardCharsets.UTF_8));
        } catch (Throwable t) {
            throw new NativeBridgeException("Failed to read Rm3dBytes buffer", t);
        } finally {
            freeBytesQuietly(handle);
        }
    }

    @Override
    public void close() {
        if (this.closed) {
            return;
        }
        this.closed = true;
        MemorySegment ctx = this.context;
        this.context = MemorySegment.NULL;
        try {
            if (!ctx.equals(MemorySegment.NULL)) {
                this.fnContextFree.invokeExact(ctx);
            }
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_context_free invocation failed", t);
        } finally {
            this.arena.close();
        }
    }

    private void freeBytesQuietly(MemorySegment handle) {
        try {
            this.fnBytesFree.invokeExact(handle);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_bytes_free invocation failed", t);
        }
    }

    private void freeMeshQuietly(MemorySegment handle) {
        try {
            this.fnMeshFree.invokeExact(handle);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_mesh_free invocation failed", t);
        }
    }

    private void ensureOpen() {
        if (this.closed) {
            throw new IllegalStateException("FfmNativeBridge has already been closed");
        }
    }

    private static int invokeAbiVersion(MethodHandle mh) {
        try {
            return (int) mh.invokeExact();
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_abi_version invocation failed", t);
        }
    }

    private static MemorySegment invokeContextNew(MethodHandle mh) {
        try {
            return (MemorySegment) mh.invokeExact();
        } catch (Throwable t) {
            throw new NativeBridgeException("rm3d_context_new invocation failed", t);
        }
    }

    @SuppressWarnings("restricted")
    private static SymbolLookup loadLibraryGlobal(Path path) {
        // SAFETY: `path` is our own validated native binary; Arena.global() prevents unloading
        // the library while rayon's global worker pool threads are still alive.
        return SymbolLookup.libraryLookup(path, Arena.global());
    }

    @SuppressWarnings("restricted")
    private static MethodHandle downcall(
            Linker linker,
            SymbolLookup lookup,
            String symbol,
            FunctionDescriptor descriptor
    ) {
        MemorySegment addr = lookup.find(symbol).orElseThrow(
                () -> new NativeBridgeException("Missing symbol in native library: " + symbol));
        // SAFETY: `descriptor` matches the `extern "C"` signature exported by `map-ffi` (ABI v4).
        return linker.downcallHandle(addr, descriptor);
    }

    private static NativeBridgeException statusException(String fn, int status) {
        String reason = switch (status) {
            case STATUS_NULL_POINTER -> "null pointer";
            case STATUS_INVALID_ARGUMENT -> "invalid argument (non-finite or out of world range)";
            case STATUS_UNKNOWN_DIMENSION -> "unknown dimension id";
            case STATUS_PANIC -> "caught panic inside Rust FFI";
            case STATUS_CORRUPT_PAYLOAD -> "corrupt RM3B binary chunk payload";
            default -> "status code " + status;
        };
        return new NativeBridgeException(fn + " failed: " + reason);
    }

    private static long offset(StructLayout layout, String field) {
        return layout.byteOffset(MemoryLayout.PathElement.groupElement(field));
    }
}
