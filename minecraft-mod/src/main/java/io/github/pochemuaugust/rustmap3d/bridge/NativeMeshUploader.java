package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Zero-copy callback invoked while a native {@code Rm3dMesh} buffer is pinned on the call stack.
 *
 * <p>Implementations (such as LWJGL {@code GL15C.nglBufferData}) must consume the raw memory
 * addresses synchronously during {@link #upload} and must never retain them after returning, as
 * the FFM bridge immediately releases the native handle in its {@code finally} block.
 */
@FunctionalInterface
public interface NativeMeshUploader {
    /**
     * Uploads or inspects native vertex and index buffers in-place without Java heap copies.
     *
     * @param vertexAddress    native pointer to interleaved 28-byte vertices ({@code 0} if empty)
     * @param vertexByteLength byte size of the vertex buffer ({@code 28 * vertexCount})
     * @param vertexCount      number of 28-byte vertices
     * @param indexAddress     native pointer to little-endian {@code u32} indices ({@code 0} if empty)
     * @param indexByteLength  byte size of the index buffer ({@code 4 * indexCount})
     * @param indexCount       number of {@code u32} triangle indices
     */
    void upload(
            long vertexAddress,
            long vertexByteLength,
            int vertexCount,
            long indexAddress,
            long indexByteLength,
            int indexCount
    );
}
