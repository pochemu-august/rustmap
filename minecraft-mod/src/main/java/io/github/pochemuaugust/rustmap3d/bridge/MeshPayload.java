package io.github.pochemuaugust.rustmap3d.bridge;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Objects;

/**
 * GPU-ready interleaved vertex and {@code u32} index buffers produced by {@code map-mesh}.
 *
 * <p>Vertex layout ({@link #VERTEX_STRIDE} = 28 bytes, little-endian):
 * {@code position: 3 x f32} (bytes 0..12), {@code normal: 3 x f32} (bytes 12..24),
 * {@code color: RGBA8 u32} (bytes 24..28).
 *
 * @param vertexCount number of 28-byte vertices
 * @param vertexBytes raw interleaved vertex bytes ({@code 28 * vertexCount})
 * @param indexCount  number of {@code u32} indices (always a multiple of 3)
 * @param indexBytes  raw little-endian {@code u32} index bytes ({@code 4 * indexCount})
 */
public record MeshPayload(
        int vertexCount,
        byte[] vertexBytes,
        int indexCount,
        byte[] indexBytes
) {
    /** Byte stride of one native {@code map_mesh::Vertex}. */
    public static final int VERTEX_STRIDE = 28;

    public MeshPayload {
        Objects.requireNonNull(vertexBytes, "vertexBytes");
        Objects.requireNonNull(indexBytes, "indexBytes");
        if (vertexBytes.length != vertexCount * VERTEX_STRIDE) {
            throw new IllegalArgumentException(
                    "vertexBytes length " + vertexBytes.length
                            + " != " + vertexCount + " * " + VERTEX_STRIDE);
        }
        if (indexBytes.length != indexCount * Integer.BYTES || indexCount % 3 != 0) {
            throw new IllegalArgumentException(
                    "Invalid index buffer: count=" + indexCount + ", bytes=" + indexBytes.length);
        }
    }

    /** Number of triangles in this mesh. */
    public int triangleCount() {
        return indexCount / 3;
    }

    /** Whether this mesh contains zero triangles (e.g. an all-void End chunk). */
    public boolean isEmpty() {
        return indexCount == 0;
    }

    /** Little-endian read-only {@link ByteBuffer} view over {@link #vertexBytes()}. */
    public ByteBuffer vertexBufferView() {
        return ByteBuffer.wrap(vertexBytes).asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
    }

    /** Little-endian read-only {@link ByteBuffer} view over {@link #indexBytes()}. */
    public ByteBuffer indexBufferView() {
        return ByteBuffer.wrap(indexBytes).asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
    }
}
