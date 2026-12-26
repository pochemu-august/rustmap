package io.github.pochemuaugust.rustmap3d.ffm;

import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.StructLayout;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.Objects;
import java.util.Optional;

/**
 * Java 22+ Foreign Function &amp; Memory (FFM) implementation of {@link NativeBridge}.
 *
 * <p>Memory ownership rules enforced here:
 * <ul>
 *   <li>The library symbols and the reusable 56-byte {@code Rm3dPlayerInfo} out-buffer live inside
 *       a dedicated {@link Arena} closed in {@link #close()}.</li>
 *   <li>{@code rm3d_context_new()} is paired 1:1 with {@code rm3d_context_free(ctx)} in
 *       {@link #close()} before the library arena is closed.</li>
 *   <li>Every {@code Rm3dBytes*} returned by {@code rm3d_context_describe(ctx)} is freed in a
 *       {@code finally} block via {@code rm3d_bytes_free(bytes)}.</li>
 * </ul>
 */
public final class FfmNativeBridge implements NativeBridge {
    private static final int STATUS_OK = 0;
    private static final int STATUS_NULL_POINTER = 1;
    private static final int STATUS_INVALID_ARGUMENT = 2;
    private static final int STATUS_UNKNOWN_DIMENSION = 3;
    private static final int STATUS_PANIC = 4;
    private static final int DIMENSION_INVALID_INPUT = -2;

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

    private static final long OFF_BLOCK_X = offset("block_x");
    private static final long OFF_BLOCK_Y = offset("block_y");
    private static final long OFF_BLOCK_Z = offset("block_z");
    private static final long OFF_CHUNK_X = offset("chunk_x");
    private static final long OFF_CHUNK_Z = offset("chunk_z");
    private static final long OFF_REGION_X = offset("region_x");
    private static final long OFF_REGION_Z = offset("region_z");
    private static final long OFF_SECTION_Y = offset("section_y");
    private static final long OFF_FACING = offset("facing");
    private static final long OFF_DIMENSION = offset("dimension");
    private static final long OFF_FLAGS = offset("flags");
    private static final long OFF_UPDATE_COUNT = offset("update_count");
    private static final long OFF_YAW = offset("yaw");
    private static final long OFF_PITCH = offset("pitch");

    static {
        if (PLAYER_INFO_LAYOUT.byteSize() != 56L) {
            throw new AssertionError("Rm3dPlayerInfo size mismatch: " + PLAYER_INFO_LAYOUT.byteSize());
        }
    }

    private final Arena arena;
    private final MemorySegment outPlayerInfo;
    private final MethodHandle fnAbiVersion;
    private final MethodHandle fnLiveObjects;
    private final MethodHandle fnContextFree;
    private final MethodHandle fnPlayerUpdate;
    private final MethodHandle fnDimensionFromKey;
    private final MethodHandle fnContextDescribe;
    private final MethodHandle fnBytesPtr;
    private final MethodHandle fnBytesLen;
    private final MethodHandle fnBytesFree;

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
            // SAFETY: `libraryPath` is our own validated native binary whose lifetime is tied to `initArena`.
            SymbolLookup lookup = SymbolLookup.libraryLookup(libraryPath, initArena);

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
            this.fnContextDescribe = downcall(linker, lookup, "rm3d_context_describe",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesPtr = downcall(linker, lookup, "rm3d_bytes_ptr",
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            this.fnBytesLen = downcall(linker, lookup, "rm3d_bytes_len",
                    FunctionDescriptor.of(ValueLayout.JAVA_LONG, ValueLayout.ADDRESS));
            this.fnBytesFree = downcall(linker, lookup, "rm3d_bytes_free",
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
    private static MethodHandle downcall(
            Linker linker,
            SymbolLookup lookup,
            String symbol,
            FunctionDescriptor descriptor
    ) {
        MemorySegment addr = lookup.find(symbol).orElseThrow(
                () -> new NativeBridgeException("Missing symbol in native library: " + symbol));
        // SAFETY: `descriptor` matches the `extern "C"` signature exported by `map-ffi` (ABI v1).
        return linker.downcallHandle(addr, descriptor);
    }

    private static NativeBridgeException statusException(String fn, int status) {
        String reason = switch (status) {
            case STATUS_NULL_POINTER -> "null pointer";
            case STATUS_INVALID_ARGUMENT -> "invalid argument (non-finite or out of world range)";
            case STATUS_UNKNOWN_DIMENSION -> "unknown dimension id";
            case STATUS_PANIC -> "caught panic inside Rust FFI";
            default -> "status code " + status;
        };
        return new NativeBridgeException(fn + " failed: " + reason);
    }

    private static long offset(String field) {
        return PLAYER_INFO_LAYOUT.byteOffset(MemoryLayout.PathElement.groupElement(field));
    }
}
