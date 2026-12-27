package io.github.pochemuaugust.rustmap3d.client.render;

import com.mojang.blaze3d.systems.RenderSystem;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.client.render.ChunkVramManager.ChunkDrawEntry;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import org.joml.Matrix3f;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import org.lwjgl.opengl.GL11C;
import org.lwjgl.opengl.GL14C;
import org.lwjgl.opengl.GL30C;

/**
 * Orchestrates OpenGL 3D rendering of cached chunk meshes and the directional player marker inside
 * {@link GlStateGuard} so vanilla Blaze3D state is completely preserved.
 */
@Environment(EnvType.CLIENT)
public final class Map3dRenderer implements AutoCloseable {
    private static final Matrix3f IDENTITY_MAT3 = new Matrix3f().identity();

    private final ChunkVramManager vramManager = new ChunkVramManager(new LwjglGlMeshBackend());
    private final Matrix4f scratchViewProj = new Matrix4f();
    private final Matrix3f scratchMarkerTransform = new Matrix3f();
    private final Vector3f scratchOffset = new Vector3f();
    private MapShaderProgram shader;

    /**
     * Synchronizes VRAM buffers and renders all visible 3D terrain chunks plus the player marker.
     */
    public void renderScene(
            NativeBridge bridge,
            MapCamera camera,
            int dimensionId,
            double playerX,
            double playerY,
            double playerZ,
            float playerYawDeg,
            int framebufferWidth,
            int framebufferHeight
    ) {
        RenderSystem.assertOnRenderThread();

        this.vramManager.syncFrame(
                bridge,
                dimensionId,
                camera.targetX(),
                camera.targetZ(),
                camera::selectLod,
                ChunkVramManager.DEFAULT_MAX_UPLOADS_PER_FRAME
        );
        GpuMeshHandle markerHandle = this.vramManager.ensurePlayerMarker(bridge);

        GlStateGuard stateGuard = GlStateGuard.capture();
        try {
            if (this.shader == null) {
                this.shader = new MapShaderProgram();
            }

            GL11C.glViewport(0, 0, Math.max(1, framebufferWidth), Math.max(1, framebufferHeight));
            GL11C.glDisable(GL11C.GL_SCISSOR_TEST);
            GL11C.glEnable(GL11C.GL_DEPTH_TEST);
            GL11C.glDepthMask(true);
            GL11C.glDepthFunc(GL11C.GL_LEQUAL);
            GL11C.glEnable(GL11C.GL_CULL_FACE);
            GL11C.glFrontFace(GL11C.GL_CCW);
            GL11C.glCullFace(GL11C.GL_BACK);
            GL11C.glEnable(GL11C.GL_BLEND);
            GL14C.glBlendFuncSeparate(
                    GL11C.GL_SRC_ALPHA,
                    GL11C.GL_ONE_MINUS_SRC_ALPHA,
                    GL11C.GL_ONE,
                    GL11C.GL_ONE_MINUS_SRC_ALPHA
            );

            // Clear only the depth buffer so our stylized gradient backdrop stays intact.
            GL11C.glClear(GL11C.GL_DEPTH_BUFFER_BIT);

            this.shader.bind();
            camera.buildViewProjectionMatrix(framebufferWidth, framebufferHeight, this.scratchViewProj);
            this.shader.setViewProj(this.scratchViewProj);

            float fogStart = Math.max(256.0f, camera.distance() * 2.2f);
            float fogEnd = Math.max(768.0f, camera.distance() * 6.5f + 512.0f);
            this.shader.setLightingAndFog(
                    0.42f, 0.82f, 0.39f,
                    0.07f, 0.11f, 0.18f,
                    fogStart, fogEnd
            );

            // 1. Draw all resident 3D chunk meshes.
            this.shader.setModelTransform(IDENTITY_MAT3);
            this.shader.setUnlitBoost(0.0f);
            for (ChunkDrawEntry entry : this.vramManager.chunkEntries()) {
                if (!entry.isDrawable()) {
                    continue;
                }
                GpuMeshHandle handle = entry.handle();
                camera.chunkRelativeOffset(entry.chunkX(), entry.chunkZ(), this.scratchOffset);
                this.shader.setModelOffset(this.scratchOffset);
                GL30C.glBindVertexArray(handle.vao());
                GL11C.glDrawElements(
                        GL11C.GL_TRIANGLES,
                        handle.indexCount(),
                        GL11C.GL_UNSIGNED_INT,
                        0L
                );
            }

            // 2. Draw the 3D directional player marker slightly above the player's position.
            if (markerHandle != null && markerHandle.indexCount() > 0) {
                camera.worldRelativeOffset(playerX, playerY + 1.2, playerZ, this.scratchOffset);
                camera.playerMarkerTransform(playerYawDeg, this.scratchMarkerTransform);
                this.shader.setModelOffset(this.scratchOffset);
                this.shader.setModelTransform(this.scratchMarkerTransform);
                this.shader.setUnlitBoost(0.28f);
                GL30C.glBindVertexArray(markerHandle.vao());
                GL11C.glDrawElements(
                        GL11C.GL_TRIANGLES,
                        markerHandle.indexCount(),
                        GL11C.GL_UNSIGNED_INT,
                        0L
                );
            }
        } finally {
            stateGuard.close();
        }
    }

    public int drawableChunkCount() {
        return this.vramManager.drawableChunkCount();
    }

    public long totalTriangles() {
        return this.vramManager.totalTriangles();
    }

    /** Releases all chunk VAOs/VBOs/EBOs safely on the render thread (e.g. on world disconnect). */
    public void releaseWorldVram() {
        if (RenderSystem.isOnRenderThread()) {
            this.vramManager.releaseChunkMeshes();
        } else {
            RenderSystem.recordRenderCall(this.vramManager::releaseChunkMeshes);
        }
    }

    @Override
    public void close() {
        if (RenderSystem.isOnRenderThread()) {
            closeOnRenderThread();
        } else {
            RenderSystem.recordRenderCall(this::closeOnRenderThread);
        }
    }

    private void closeOnRenderThread() {
        this.vramManager.close();
        if (this.shader != null) {
            this.shader.close();
            this.shader = null;
        }
    }
}
