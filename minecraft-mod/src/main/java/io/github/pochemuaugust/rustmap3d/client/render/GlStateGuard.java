package io.github.pochemuaugust.rustmap3d.client.render;

import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import org.lwjgl.opengl.GL11C;
import org.lwjgl.opengl.GL13C;
import org.lwjgl.opengl.GL14C;
import org.lwjgl.opengl.GL15C;
import org.lwjgl.opengl.GL20C;
import org.lwjgl.opengl.GL30C;

/**
 * RAII snapshot of OpenGL context state taken before RustMap3D's custom 3D pass and restored on
 * {@link #close()} so Minecraft's Blaze3D / {@code GuiGraphics} pipeline is never corrupted.
 *
 * <p>Note: {@code GL_ELEMENT_ARRAY_BUFFER_BINDING} is part of each VAO's internal state in OpenGL
 * Core Profile, so restoring {@code prevVao} restores the caller's element buffer binding intact.
 */
@Environment(EnvType.CLIENT)
public final class GlStateGuard implements AutoCloseable {
    private final int prevProgram;
    private final int prevVao;
    private final int prevArrayBuffer;
    private final int prevActiveTexture;
    private final int[] prevViewport = new int[4];
    private final int[] prevScissorBox = new int[4];
    private final boolean prevScissorEnabled;
    private final boolean prevDepthTest;
    private final boolean prevDepthMask;
    private final int prevDepthFunc;
    private final boolean prevCullFace;
    private final int prevCullFaceMode;
    private final int prevFrontFace;
    private final boolean prevBlend;
    private final int prevBlendSrcRgb;
    private final int prevBlendDstRgb;
    private final int prevBlendSrcAlpha;
    private final int prevBlendDstAlpha;

    private GlStateGuard() {
        this.prevProgram = GL11C.glGetInteger(GL20C.GL_CURRENT_PROGRAM);
        this.prevVao = GL11C.glGetInteger(GL30C.GL_VERTEX_ARRAY_BINDING);
        this.prevArrayBuffer = GL11C.glGetInteger(GL15C.GL_ARRAY_BUFFER_BINDING);
        this.prevActiveTexture = GL11C.glGetInteger(GL13C.GL_ACTIVE_TEXTURE);
        GL11C.glGetIntegerv(GL11C.GL_VIEWPORT, this.prevViewport);
        GL11C.glGetIntegerv(GL11C.GL_SCISSOR_BOX, this.prevScissorBox);
        this.prevScissorEnabled = GL11C.glIsEnabled(GL11C.GL_SCISSOR_TEST);
        this.prevDepthTest = GL11C.glIsEnabled(GL11C.GL_DEPTH_TEST);
        this.prevDepthMask = GL11C.glGetBoolean(GL11C.GL_DEPTH_WRITEMASK);
        this.prevDepthFunc = GL11C.glGetInteger(GL11C.GL_DEPTH_FUNC);
        this.prevCullFace = GL11C.glIsEnabled(GL11C.GL_CULL_FACE);
        this.prevCullFaceMode = GL11C.glGetInteger(GL11C.GL_CULL_FACE_MODE);
        this.prevFrontFace = GL11C.glGetInteger(GL11C.GL_FRONT_FACE);
        this.prevBlend = GL11C.glIsEnabled(GL11C.GL_BLEND);
        this.prevBlendSrcRgb = GL11C.glGetInteger(GL14C.GL_BLEND_SRC_RGB);
        this.prevBlendDstRgb = GL11C.glGetInteger(GL14C.GL_BLEND_DST_RGB);
        this.prevBlendSrcAlpha = GL11C.glGetInteger(GL14C.GL_BLEND_SRC_ALPHA);
        this.prevBlendDstAlpha = GL11C.glGetInteger(GL14C.GL_BLEND_DST_ALPHA);
    }

    /** Captures the current OpenGL state on the render thread. */
    public static GlStateGuard capture() {
        return new GlStateGuard();
    }

    @Override
    public void close() {
        GL20C.glUseProgram(this.prevProgram);
        GL30C.glBindVertexArray(this.prevVao);
        GL15C.glBindBuffer(GL15C.GL_ARRAY_BUFFER, this.prevArrayBuffer);
        GL13C.glActiveTexture(this.prevActiveTexture);

        GL11C.glViewport(
                this.prevViewport[0],
                this.prevViewport[1],
                this.prevViewport[2],
                this.prevViewport[3]
        );
        GL11C.glScissor(
                this.prevScissorBox[0],
                this.prevScissorBox[1],
                this.prevScissorBox[2],
                this.prevScissorBox[3]
        );
        setCap(GL11C.GL_SCISSOR_TEST, this.prevScissorEnabled);

        setCap(GL11C.GL_DEPTH_TEST, this.prevDepthTest);
        GL11C.glDepthMask(this.prevDepthMask);
        GL11C.glDepthFunc(this.prevDepthFunc);

        setCap(GL11C.GL_CULL_FACE, this.prevCullFace);
        GL11C.glCullFace(this.prevCullFaceMode);
        GL11C.glFrontFace(this.prevFrontFace);

        setCap(GL11C.GL_BLEND, this.prevBlend);
        GL14C.glBlendFuncSeparate(
                this.prevBlendSrcRgb,
                this.prevBlendDstRgb,
                this.prevBlendSrcAlpha,
                this.prevBlendDstAlpha
        );
    }

    private static void setCap(int cap, boolean enabled) {
        if (enabled) {
            GL11C.glEnable(cap);
        } else {
            GL11C.glDisable(cap);
        }
    }
}
