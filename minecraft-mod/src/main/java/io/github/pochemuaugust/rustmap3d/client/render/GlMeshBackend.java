package io.github.pochemuaugust.rustmap3d.client.render;

import java.nio.ByteBuffer;

/**
 * Thin abstraction over GPU vertex/index buffer allocation, zero-copy native upload, and deletion.
 *
 * <p>Implemented in-game by {@link Blaze3dMeshBackend} (RenderPearl/Blaze3D — works natively on
 * both Vulkan and OpenGL) and by a deterministic mock backend in JUnit tests.
 */
public interface GlMeshBackend {
    /**
     * Allocates a new GPU vertex + index buffer pair and uploads the direct native buffers.
     */
    GpuMeshHandle createAndUpload(
            ByteBuffer vertexBuffer,
            int vertexCount,
            ByteBuffer indexBuffer,
            int indexCount
    );

    /**
     * Replaces the buffer contents of an existing GPU mesh in-place when capacity permits, or
     * cleanly destroys and reallocates the buffers without leaking VRAM.
     */
    GpuMeshHandle reupload(
            GpuMeshHandle existing,
            ByteBuffer vertexBuffer,
            int vertexCount,
            ByteBuffer indexBuffer,
            int indexCount
    );

    /** Releases all GPU buffers owned by {@code handle}. */
    void delete(GpuMeshHandle handle);
}
