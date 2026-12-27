package io.github.pochemuaugust.rustmap3d.bridge;

import java.nio.ByteBuffer;

/**
 * Zero-copy callback invoked while a native {@code Rm3dMesh} buffer is pinned on the call stack.
 *
 * <p>Both {@code vertexBuffer} and {@code indexBuffer} are direct {@link ByteBuffer} views over
 * the native Rust allocations (never copied onto the Java heap). Implementations (such as
 * Minecraft 26.4.1 RenderPearl/Blaze3D {@code GpuDevice.createBuffer} and
 * {@code CommandEncoder.writeToBuffer}) must consume them synchronously during {@link #upload} and
 * must never retain references after returning, as the FFM bridge releases the native handle in
 * its {@code finally} block.
 */
@FunctionalInterface
public interface NativeMeshUploader {
    /**
     * Uploads or inspects native vertex and index buffers in-place without Java heap copies.
     *
     * @param vertexBuffer direct native byte view of interleaved 28-byte vertices (empty if 0)
     * @param vertexCount  number of 28-byte vertices
     * @param indexBuffer  direct native byte view of little-endian {@code u32} indices (empty if 0)
     * @param indexCount   number of {@code u32} triangle indices
     */
    void upload(
            ByteBuffer vertexBuffer,
            int vertexCount,
            ByteBuffer indexBuffer,
            int indexCount
    );
}
