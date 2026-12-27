package io.github.pochemuaugust.rustmap3d.client.render;

/**
 * OpenGL buffer object identifiers owned by a single uploaded 3D mesh in VRAM.
 *
 * @param vao         OpenGL Vertex Array Object id
 * @param vbo         OpenGL Vertex Buffer Object id ({@code GL_ARRAY_BUFFER})
 * @param ebo         OpenGL Element Buffer Object id ({@code GL_ELEMENT_ARRAY_BUFFER})
 * @param vertexCount number of 28-byte vertices uploaded
 * @param indexCount  number of {@code u32} indices uploaded
 */
public record GpuMeshHandle(int vao, int vbo, int ebo, int vertexCount, int indexCount) {
}
