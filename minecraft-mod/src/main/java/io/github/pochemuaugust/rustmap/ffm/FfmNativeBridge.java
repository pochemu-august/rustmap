package io.github.pochemuaugust.rustmap.ffm;

import io.github.pochemuaugust.rustmap.bridge.CacheStats;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap.bridge.StructurePin;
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
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Java 25+ Foreign Function &amp; Memory (FFM) implementation of {@link NativeBridge} (ABI v11).
 *
 * <p>The native library mapping is cached in {@link Arena#global()} so {@code rayon}'s process-wide
 * worker pool is never unmapped while threads are alive, while each {@code RmContext} and
 * per-instance scratch {@link Arena} are released deterministically in {@link #close()}.
 */
public final class FfmNativeBridge implements NativeBridge {
    private static final int STATUS_OK = 0;
    private static final int STATUS_NULL_POINTER = 1;
    private static final int STATUS_INVALID_ARGUMENT = 2;
    private static final int STATUS_UNKNOWN_DIMENSION = 3;
    private static final int STATUS_PANIC = 4;
    private static final int STATUS_CORRUPT_PAYLOAD = 5;
    private static final int DIMENSION_INVALID_INPUT = -2;

    private static final ConcurrentHashMap<Path, SymbolLookup> LOADED_LIBRARIES =
            new ConcurrentHashMap<>();

    /** Exact C layout of {@code RmPlayerInfo} (56 bytes, 4-byte aligned, no padding). */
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

    /** Exact C layout of {@code RmCacheStats} (48 bytes, 8-byte aligned, no padding). */
    private static final StructLayout CACHE_STATS_LAYOUT = MemoryLayout.structLayout(
            ValueLayout.JAVA_INT.withName("cached_chunks"),
            ValueLayout.JAVA_INT.withName("cached_tiles"),
            ValueLayout.JAVA_LONG.withName("tile_hits"),
            ValueLayout.JAVA_LONG.withName("tile_misses"),
            ValueLayout.JAVA_LONG.withName("tile_evictions"),
            ValueLayout.JAVA_LONG.withName("chunk_evictions"),
            ValueLayout.JAVA_INT.withName("pending_tiles"),
            ValueLayout.JAVA_INT.withName("pending_structures")
    );

    /** Exact C layout of {@code RmStructurePin} (12 bytes, 4-byte aligned, no padding). */
    private static final StructLayout STRUCTURE_PIN_LAYOUT = MemoryLayout.structLayout(
            ValueLayout.JAVA_INT.withName("block_x"),
            ValueLayout.JAVA_INT.withName("block_z"),
            ValueLayout.JAVA_INT.withName("kind")
    );
    private static final long STRUCTURE_PIN_STRIDE = STRUCTURE_PIN_LAYOUT.byteSize();
    private static final long OFF_SP_X = offset(STRUCTURE_PIN_LAYOUT, "block_x");
    private static final long OFF_SP_Z = offset(STRUCTURE_PIN_LAYOUT, "block_z");
    private static final long OFF_SP_KIND = offset(STRUCTURE_PIN_LAYOUT, "kind");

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

    private static final long OFF_CS_CACHED_CHUNKS = offset(CACHE_STATS_LAYOUT, "cached_chunks");
    private static final long OFF_CS_CACHED_TILES = offset(CACHE_STATS_LAYOUT, "cached_tiles");
    private static final long OFF_CS_TILE_HITS = offset(CACHE_STATS_LAYOUT, "tile_hits");
    private static final long OFF_CS_TILE_MISSES = offset(CACHE_STATS_LAYOUT, "tile_misses");
    private static final long OFF_CS_TILE_EVICTIONS = offset(CACHE_STATS_LAYOUT, "tile_evictions");
    private static final long OFF_CS_CHUNK_EVICTIONS = offset(CACHE_STATS_LAYOUT, "chunk_evictions");
    private static final long OFF_CS_PENDING_TILES = offset(CACHE_STATS_LAYOUT, "pending_tiles");
    private static final long OFF_CS_PENDING_STRUCTURES =
            offset(CACHE_STATS_LAYOUT, "pending_structures");

    static {
        if (PLAYER_INFO_LAYOUT.byteSize() != 56L) {
            throw new AssertionError("RmPlayerInfo size mismatch: " + PLAYER_INFO_LAYOUT.byteSize());
        }
        if (CACHE_STATS_LAYOUT.byteSize() != 48L) {
            throw new AssertionError("RmCacheStats size mismatch: " + CACHE_STATS_LAYOUT.byteSize());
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
    private final MethodHandle fnSampleBiomeName;
    private final MethodHandle fnFindStructures;
    private final MethodHandle fnFindNearestStructure;
    private final MethodHandle fnEstimateSpawn;
    private final MethodHandle fnFindNearestBiome;
    private final MethodHandle fnRender2dMap;
    private final MethodHandle fnContextDescribe;
    private final MethodHandle fnBytesPtr;
    private final MethodHandle fnBytesLen;
    private final MethodHandle fnBytesFree;
    private final MethodHandle fnIngestChunks;
    private final MethodHandle fnRemoveChunk;
    private final MethodHandle fnCacheStats;
    private final MethodHandle fnCacheClear;

    private MemorySegment context;
    private final int abiVersion;
    private boolean closed;

    public FfmNativeBridge(Path libraryPath) {
        Objects.requireNonNull(libraryPath, "libraryPath");
        if (ValueLayout.ADDRESS.byteSize() != 8L) {
            throw new NativeBridgeException("Only 64-bit platforms are supported.");
        }

        Arena initArena = Arena.ofShared();
        MemorySegment initCtx = MemorySegment.NULL;
        MethodHandle contextFreeHandle = null;
        boolean success = false;
        try {
            Linker linker = Linker.nativeLinker();
            Path canonicalPath = libraryPath.toAbsolutePath().normalize();
            SymbolLookup lookup = LOADED_LIBRARIES.computeIfAbsent(
                    canonicalPath, FfmNativeBridge::loadLibraryGlobal);

            this.fnAbiVersion = downcall(linker, lookup, "rm_abi_version",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT));
            this.fnLiveObjects = downcall(linker, lookup, "rm_live_objects",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG));
            MethodHandle fnContextNew = downcall(linker, lookup, "rm_context_new",
                    FunctionDescriptor.of(ValueLayout.ADDRESS));
            contextFreeHandle = downcall(linker, lookup, "rm_context_free",
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));
            this.fnContextFree = contextFreeHandle;
            this.fnPlayerUpdate = downcall(linker, lookup, "rm_player_update",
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
            this.fnDimensionFromKey = downcall(linker, lookup, "rm_dimension_from_key",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnSetWorldSeed = downcall(linker, lookup, "rm_set_world_seed",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_BYTE,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnSampleBiomeName = downcall(linker, lookup, "rm_sample_biome_name",
                    FunctionDescriptor.of(
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT
                    ));
            this.fnFindStructures = downcall(linker, lookup, "rm_find_structures",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS
                    ));
            this.fnFindNearestStructure = downcall(linker, lookup, "rm_find_nearest_structure",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS
                    ));
            this.fnEstimateSpawn = downcall(linker, lookup, "rm_estimate_spawn",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS
                    ));
            this.fnFindNearestBiome = downcall(linker, lookup, "rm_find_nearest_biome",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS
                    ));
            this.fnRender2dMap = downcall(linker, lookup, "rm_render_2d_map",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_DOUBLE,
                            ValueLayout.JAVA_FLOAT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG
                    ));
            this.fnContextDescribe = downcall(linker, lookup, "rm_context_describe",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesPtr = downcall(linker, lookup, "rm_bytes_ptr",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesLen = downcall(linker, lookup, "rm_bytes_len",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG, ValueLayout.ADDRESS));
            this.fnBytesFree = downcall(linker, lookup, "rm_bytes_free",
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));
            this.fnIngestChunks = downcall(linker, lookup, "rm_ingest_chunks",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_LONG,
                            ValueLayout.ADDRESS
                    ));
            this.fnRemoveChunk = downcall(linker, lookup, "rm_remove_chunk",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT,
                            ValueLayout.JAVA_INT
                    ));
            this.fnCacheStats = downcall(linker, lookup, "rm_cache_stats",
                    FunctionDescriptor.of(
                            ValueLayout.JAVA_INT,
                            ValueLayout.ADDRESS,
                            ValueLayout.ADDRESS
                    ));
            this.fnCacheClear = downcall(linker, lookup, "rm_cache_clear",
                    FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS));

            this.abiVersion = invokeAbiVersion(this.fnAbiVersion);
            if (this.abiVersion != EXPECTED_ABI_VERSION) {
                throw new NativeBridgeException(
                        "Native ABI version mismatch: expected " + EXPECTED_ABI_VERSION
                                + ", got " + this.abiVersion);
            }

            initCtx = invokeContextNew(fnContextNew);
            if (initCtx.equals(MemorySegment.NULL)) {
                throw new NativeBridgeException("rm_context_new returned NULL");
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
                        // Best-effort cleanup before propagating initialization failure.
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
            throw new NativeBridgeException("rm_live_objects invocation failed", t);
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
            throw new NativeBridgeException("rm_dimension_from_key invocation failed", t);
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
                    this.context, x, y, z, yaw, pitch, dimensionId, this.outPlayerInfo);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_player_update invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_player_update", status);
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
                    this.context, (byte) (hasSeed ? 1 : 0), seed);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_set_world_seed invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_set_world_seed", status);
        }
    }

    @Override
    public Optional<String> sampleBiomeName(int dimensionId, int blockX, int blockZ) {
        ensureOpen();
        MemorySegment handle;
        try {
            handle = (MemorySegment) this.fnSampleBiomeName.invokeExact(
                    this.context, dimensionId, blockX, blockZ);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_sample_biome_name invocation failed", t);
        }
        return readAndFreeBytes(handle);
    }

    @Override
    public List<StructurePin> findStructures(
            int dimensionId,
            int minBlockX,
            int maxBlockX,
            int minBlockZ,
            int maxBlockZ,
            int enabledMask,
            int maxResults
    ) {
        ensureOpen();
        int cap = Math.max(0, Math.min(maxResults, 1024));
        if (cap == 0 || enabledMask == 0) {
            return List.of();
        }
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment buf = callArena.allocate(STRUCTURE_PIN_LAYOUT, cap);
            int status = (int) this.fnFindStructures.invokeExact(
                    this.context,
                    dimensionId,
                    minBlockX,
                    maxBlockX,
                    minBlockZ,
                    maxBlockZ,
                    enabledMask,
                    buf,
                    cap,
                    this.outU32
            );
            if (status != STATUS_OK) {
                throw statusException("rm_find_structures", status);
            }
            int written = this.outU32.get(ValueLayout.JAVA_INT, 0L);
            List<StructurePin> list = new ArrayList<>(written);
            for (int i = 0; i < written; i++) {
                long base = i * STRUCTURE_PIN_STRIDE;
                list.add(StructurePin.fromPacked(
                        buf.get(ValueLayout.JAVA_INT, base + OFF_SP_X),
                        buf.get(ValueLayout.JAVA_INT, base + OFF_SP_Z),
                        buf.get(ValueLayout.JAVA_INT, base + OFF_SP_KIND)
                ));
            }
            return list;
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_find_structures invocation failed", t);
        }
    }

    @Override
    public Optional<StructurePin> findNearestStructure(
            int dimensionId,
            int centerX,
            int centerZ,
            int enabledMask,
            int maxRadiusBlocks
    ) {
        ensureOpen();
        if (enabledMask == 0 || maxRadiusBlocks <= 0) {
            return Optional.empty();
        }
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment pinSeg = callArena.allocate(STRUCTURE_PIN_LAYOUT);
            MemorySegment foundSeg = callArena.allocate(ValueLayout.JAVA_BYTE);
            int status = (int) this.fnFindNearestStructure.invokeExact(
                    this.context,
                    dimensionId,
                    centerX,
                    centerZ,
                    enabledMask,
                    maxRadiusBlocks,
                    pinSeg,
                    foundSeg
            );
            if (status != STATUS_OK) {
                throw statusException("rm_find_nearest_structure", status);
            }
            if (foundSeg.get(ValueLayout.JAVA_BYTE, 0L) == 0) {
                return Optional.empty();
            }
            return Optional.of(StructurePin.fromPacked(
                    pinSeg.get(ValueLayout.JAVA_INT, OFF_SP_X),
                    pinSeg.get(ValueLayout.JAVA_INT, OFF_SP_Z),
                    pinSeg.get(ValueLayout.JAVA_INT, OFF_SP_KIND)
            ));
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_find_nearest_structure invocation failed", t);
        }
    }

    @Override
    public Optional<int[]> estimateWorldSpawn() {
        ensureOpen();
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment outX = callArena.allocate(ValueLayout.JAVA_INT);
            MemorySegment outZ = callArena.allocate(ValueLayout.JAVA_INT);
            MemorySegment outFound = callArena.allocate(ValueLayout.JAVA_BYTE);
            int status = (int) this.fnEstimateSpawn.invokeExact(this.context, outX, outZ, outFound);
            if (status != STATUS_OK) {
                throw statusException("rm_estimate_spawn", status);
            }
            if (outFound.get(ValueLayout.JAVA_BYTE, 0L) == 0) {
                return Optional.empty();
            }
            return Optional.of(new int[]{
                    outX.get(ValueLayout.JAVA_INT, 0L),
                    outZ.get(ValueLayout.JAVA_INT, 0L)
            });
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_estimate_spawn invocation failed", t);
        }
    }

    @Override
    public Optional<int[]> findNearestBiome(
            int dimensionId,
            int centerX,
            int centerZ,
            String biomeName,
            int maxRadiusBlocks
    ) {
        Objects.requireNonNull(biomeName, "biomeName");
        ensureOpen();
        byte[] utf8 = biomeName.getBytes(StandardCharsets.UTF_8);
        if (utf8.length == 0) {
            return Optional.empty();
        }
        try (Arena callArena = Arena.ofConfined()) {
            MemorySegment nameSeg = callArena.allocateFrom(ValueLayout.JAVA_BYTE, utf8);
            MemorySegment outX = callArena.allocate(ValueLayout.JAVA_INT);
            MemorySegment outZ = callArena.allocate(ValueLayout.JAVA_INT);
            MemorySegment outFound = callArena.allocate(ValueLayout.JAVA_BYTE);
            int status = (int) this.fnFindNearestBiome.invokeExact(
                    this.context,
                    dimensionId,
                    centerX,
                    centerZ,
                    nameSeg,
                    (long) utf8.length,
                    maxRadiusBlocks,
                    outX,
                    outZ,
                    outFound
            );
            if (status != STATUS_OK) {
                throw statusException("rm_find_nearest_biome", status);
            }
            if (outFound.get(ValueLayout.JAVA_BYTE, 0L) == 0) {
                return Optional.empty();
            }
            return Optional.of(new int[]{
                    outX.get(ValueLayout.JAVA_INT, 0L),
                    outZ.get(ValueLayout.JAVA_INT, 0L)
            });
        } catch (NativeBridgeException e) {
            throw e;
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_find_nearest_biome invocation failed", t);
        }
    }

    @Override
    public void render2dMap(
            int dimensionId,
            double centerX,
            double centerZ,
            float blocksPerPixel,
            int width,
            int height,
            int overlayFlags,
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
                    overlayFlags,
                    target,
                    target.byteSize()
            );
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_render_2d_map invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_render_2d_map", status);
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
                    this.context, seg, (long) batchPacket.length, this.outU32);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_ingest_chunks invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_ingest_chunks", status);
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
            throw new NativeBridgeException("rm_remove_chunk invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_remove_chunk", status);
        }
    }

    @Override
    public CacheStats cacheStats() {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnCacheStats.invokeExact(this.context, this.outCacheStats);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_cache_stats invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_cache_stats", status);
        }
        MemorySegment s = this.outCacheStats;
        return new CacheStats(
                s.get(ValueLayout.JAVA_INT, OFF_CS_CACHED_CHUNKS),
                s.get(ValueLayout.JAVA_INT, OFF_CS_CACHED_TILES),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_TILE_HITS),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_TILE_MISSES),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_TILE_EVICTIONS),
                s.get(ValueLayout.JAVA_LONG, OFF_CS_CHUNK_EVICTIONS),
                s.get(ValueLayout.JAVA_INT, OFF_CS_PENDING_TILES),
                s.get(ValueLayout.JAVA_INT, OFF_CS_PENDING_STRUCTURES)
        );
    }

    @Override
    public void clearCache() {
        ensureOpen();
        int status;
        try {
            status = (int) this.fnCacheClear.invokeExact(this.context);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_cache_clear invocation failed", t);
        }
        if (status != STATUS_OK) {
            throw statusException("rm_cache_clear", status);
        }
    }

    @Override
    public Optional<String> describeContext() {
        ensureOpen();
        MemorySegment handle;
        try {
            handle = (MemorySegment) this.fnContextDescribe.invokeExact(this.context);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_context_describe invocation failed", t);
        }
        return readAndFreeBytes(handle);
    }

    @SuppressWarnings("restricted")
    private Optional<String> readAndFreeBytes(MemorySegment handle) {
        if (handle.equals(MemorySegment.NULL)) {
            return Optional.empty();
        }
        try {
            long len = (long) this.fnBytesLen.invokeExact(handle);
            if (len == 0L) {
                return Optional.of("");
            }
            MemorySegment ptr = (MemorySegment) this.fnBytesPtr.invokeExact(handle);
            // SAFETY: `ptr` points to `len` initialized UTF-8 bytes owned by `handle` until `finally`.
            byte[] bytes = ptr.reinterpret(len).toArray(ValueLayout.JAVA_BYTE);
            return Optional.of(new String(bytes, StandardCharsets.UTF_8));
        } catch (Throwable t) {
            throw new NativeBridgeException("Failed to read RmBytes buffer", t);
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
            throw new NativeBridgeException("rm_context_free invocation failed", t);
        } finally {
            this.arena.close();
        }
    }

    private void freeBytesQuietly(MemorySegment handle) {
        try {
            this.fnBytesFree.invokeExact(handle);
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_bytes_free invocation failed", t);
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
            throw new NativeBridgeException("rm_abi_version invocation failed", t);
        }
    }

    private static MemorySegment invokeContextNew(MethodHandle mh) {
        try {
            return (MemorySegment) mh.invokeExact();
        } catch (Throwable t) {
            throw new NativeBridgeException("rm_context_new invocation failed", t);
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
        // SAFETY: `descriptor` matches the `extern "C"` signature exported by `map-ffi` (ABI v5).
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
