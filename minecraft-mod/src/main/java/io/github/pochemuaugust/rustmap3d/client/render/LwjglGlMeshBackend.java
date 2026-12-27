package io.github.pochemuaugust.rustmap3d.client.render;

import io.github.pochemuaugust.rustmap3d.bridge.MeshPayload;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import org.lwjgl.opengl.GL11C;
import org.lwjgl.opengl.GL15C;
import org.lwjgl.opengl.GL20C;
import org.lwjgl.opengl.GL30C;

/**
 * Zero-copy LWJGL OpenGL 3.2+ Core implementation of {@link GlMeshBackend}.
 *
 * <p>Transfers interleaved 28-byte {@code map_mesh::Vertex} data and {@code u32} indices directly
 * from Rust's native heap address into GPU VRAM via {@link GL15C#nglBufferData}, avoiding any
 * intermediate {@code byte[]} or {@code ByteBuffer} allocation.
 */
@Environment(EnvType.CLIENT)
public final class LwjglGlMeshBackend implements GlMeshBackend {
    public static final int ATTR_POS = 0;
    public static final int ATTR_NORMAL = 1;
    public static final int ATTR_COLOR = 2;

    @Override
    public GpuMeshHandle createAndUpload(
            long vertexAddress,
            long vertexByteLength,
            int vertexCount,
            long indexAddress,
            long indexByteLength,
            int indexCount
    ) {
        int vao = GL30C.glGenVertexArrays();
        int vbo = GL15C.glGenBuffers();
        int ebo = GL15C.glGenBuffers();

        GL30C.glBindVertexArray(vao);
        GL15C.glBindBuffer(GL15C.GL_ARRAY_BUFFER, vbo);
        GL15C.nglBufferData(
                GL15C.GL_ARRAY_BUFFER,
                vertexByteLength,
                vertexAddress,
                GL15C.GL_STATIC_DRAW
        );

        GL15C.glBindBuffer(GL15C.GL_ELEMENT_ARRAY_BUFFER, ebo);
        GL15C.nglBufferData(
                GL15C.GL_ELEMENT_ARRAY_BUFFER,
                indexByteLength,
                indexAddress,
                GL15C.GL_STATIC_DRAW
        );

        int stride = MeshPayload.VERTEX_STRIDE;
        // position: [f32; 3] at byte offset 0
        GL20C.glEnableVertexAttribArray(ATTR_POS);
        GL20C.glVertexAttribPointer(ATTR_POS, 3, GL11C.GL_FLOAT, false, stride, 0L);
        // normal: [f32; 3] at byte offset 12
        GL20C.glEnableVertexAttribArray(ATTR_NORMAL);
        GL20C.glVertexAttribPointer(ATTR_NORMAL, 3, GL11C.GL_FLOAT, false, stride, 12L);
        // color: RGBA8 [u8; 4] normalized to [0.0, 1.0] at byte offset 24
        GL20C.glEnableVertexAttribArray(ATTR_COLOR);
        GL20C.glVertexAttribPointer(ATTR_COLOR, 4, GL11C.GL_UNSIGNED_BYTE, true, stride, 24L);

        GL30C.glBindVertexArray(0);
        GL15C.glBindBuffer(GL15C.GL_ARRAY_BUFFER, 0);

        return new GpuMeshHandle(vao, vbo, ebo, vertexCount, indexCount);
    }

    @Override
    public GpuMeshHandle reupload(
            GpuMeshHandle existing,
            long vertexAddress,
            long vertexByteLength,
            int vertexCount,
            long indexAddress,
            long indexByteLength,
            int indexCount
    ) {
        GL30C.glBindVertexArray(existing.vao());
        GL15C.glBindBuffer(GL15C.GL_ARRAY_BUFFER, existing.vbo());
        GL15C.nglBufferData(
                GL15C.GL_ARRAY_BUFFER,
                vertexByteLength,
                vertexAddress,
                GL15C.GL_STATIC_DRAW
        );

        GL15C.glBindBuffer(GL15C.GL_ELEMENT_ARRAY_BUFFER, existing.ebo());
        GL15C.nglBufferData(
                GL15C.GL_ELEMENT_ARRAY_BUFFER,
                indexByteLength,
                indexAddress,
                GL15C.GL_STATIC_DRAW
        );

        GL30C.glBindVertexArray(0);
        GL15C.glBindBuffer(GL15C.GL_ARRAY_BUFFER, 0);

        return new GpuMeshHandle(existing.vao(), existing.vbo(), existing.ebo(), vertexCount, indexCount);
    }

    @Override
    public void delete(GpuMeshHandle handle) {
        if (handle == null) {
            return;
        }
        GL30C.glDeleteVertexArrays(handle.vao());
        GL15C.glDeleteBuffers(handle.vbo());
        GL15C.glDeleteBuffers(handle.ebo());
    }
}
