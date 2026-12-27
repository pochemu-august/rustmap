package io.github.pochemuaugust.rustmap3d.client.render;

/**
 * Thin abstraction over OpenGL VAO/VBO/EBO allocation, zero-copy native re-specification, and
 * deletion so VRAM lifecycle guarantees can be verified deterministically in JUnit tests as well
 * as executed via LWJGL in-game.
 */
public interface GlMeshBackend {
    /**
     * Allocates a new VAO + VBO + EBO triple and uploads {@code vertexByteLength} /
     * {@code indexByteLength} bytes directly from the native addresses.
     */
    GpuMeshHandle createAndUpload(
            long vertexAddress,
            long vertexByteLength,
            int vertexCount,
            long indexAddress,
            long indexByteLength,
            int indexCount
    );

    /**
     * Replaces the buffer contents of an existing VAO + VBO + EBO triple in-place without leaking
     * or reallocating GL object names, returning the updated handle metadata.
     */
    GpuMeshHandle reupload(
            GpuMeshHandle existing,
            long vertexAddress,
            long vertexByteLength,
            int vertexCount,
            long indexAddress,
            long indexByteLength,
            int indexCount
    );

    /** Deletes the VAO, VBO and EBO owned by {@code handle}. */
    void delete(GpuMeshHandle handle);
}
