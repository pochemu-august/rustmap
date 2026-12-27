package io.github.pochemuaugust.rustmap3d.client.render;

/**
 * GPU buffer handles owned by a single uploaded 3D mesh in VRAM.
 *
 * <p>The backend-specific buffer objects ({@code com.mojang.renderpearl.api.buffers.GpuBuffer}
 * in-game on Vulkan/OpenGL, or {@code null} in headless unit tests) are stored generically so
 * {@link ChunkVramManager} can be unit-tested without an active GPU device.
 *
 * @param id             unique monotonic handle identifier
 * @param vertexResource backend vertex buffer object (e.g. {@code GpuBuffer})
 * @param indexResource  backend index buffer object (e.g. {@code GpuBuffer})
 * @param vertexCount    number of 28-byte vertices uploaded
 * @param indexCount     number of {@code u32} indices uploaded
 */
public record GpuMeshHandle(
        long id,
        Object vertexResource,
        Object indexResource,
        int vertexCount,
        int indexCount
) {
}
