package io.github.pochemuaugust.rustmap3d.client.render;

import com.mojang.blaze3d.pipeline.RenderPipeline;
import com.mojang.blaze3d.pipeline.ShaderSource;
import com.mojang.blaze3d.pipeline.TextureTarget;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.vertex.VertexFormat;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.buffers.GpuBuffer;
import com.mojang.renderpearl.api.buffers.GpuBufferSlice;
import com.mojang.renderpearl.api.buffers.TransientMemory;
import com.mojang.renderpearl.api.commands.CommandEncoder;
import com.mojang.renderpearl.api.commands.RenderPass;
import com.mojang.renderpearl.api.device.GpuDevice;
import com.mojang.renderpearl.api.pipeline.BindGroupLayout;
import com.mojang.renderpearl.api.pipeline.BlendFunction;
import com.mojang.renderpearl.api.pipeline.ColorTargetState;
import com.mojang.renderpearl.api.pipeline.CompareOp;
import com.mojang.renderpearl.api.pipeline.CompiledRenderPipeline;
import com.mojang.renderpearl.api.pipeline.DepthStencilState;
import com.mojang.renderpearl.api.pipeline.IndexType;
import com.mojang.renderpearl.api.pipeline.PolygonMode;
import com.mojang.renderpearl.api.pipeline.PrimitiveTopology;
import com.mojang.renderpearl.api.pipeline.RenderPassLayout;
import com.mojang.renderpearl.api.pipeline.ShaderType;
import com.mojang.renderpearl.api.pipeline.UniformType;
import com.mojang.renderpearl.api.textures.AddressMode;
import com.mojang.renderpearl.api.textures.FilterMode;
import com.mojang.renderpearl.api.textures.GpuSampler;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.client.render.ChunkVramManager.ChunkDrawEntry;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.OptionalDouble;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.resources.Identifier;
import org.joml.Matrix3f;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import org.joml.Vector4f;

/**
 * Native RenderPearl/Blaze3D 3D world-map renderer (works identically on Vulkan and OpenGL).
 *
 * <p>Renders all visible 3D terrain chunks and the directional player marker into a dedicated
 * offscreen {@link TextureTarget} ({@code RGBA8_UNORM + D32_FLOAT}) using a compiled
 * {@link RenderPipeline} and {@link TransientMemory} std140 UBO slices, then composites the result
 * cleanly onto the GUI via {@link GuiGraphicsExtractor#blit}.
 */
@Environment(EnvType.CLIENT)
public final class Map3dRenderer implements AutoCloseable {
    private static final int MAP_FRAME_UBO_BYTES = 96;      // mat4 (64) + vec4 (16) + vec4 (16)
    private static final int DRAW_TRANSFORM_UBO_BYTES = 80; // mat4 (64) + vec4 (16)
    private static final Vector4f CLEAR_COLOR = new Vector4f(0.055f, 0.085f, 0.145f, 1.0f);

    private static final Identifier PIPELINE_ID =
            Identifier.fromNamespaceAndPath("rustmap3d", "map3d_terrain");
    private static final Identifier VERTEX_SHADER_ID =
            Identifier.fromNamespaceAndPath("rustmap3d", "core/map3d");
    private static final Identifier FRAGMENT_SHADER_ID =
            Identifier.fromNamespaceAndPath("rustmap3d", "core/map3d");

    private static final String VERTEX_SHADER_GLSL = """
            #version 330
            #extension GL_ARB_separate_shader_objects : require

            layout(std140) uniform MapFrame {
                mat4 ViewProj;
                vec4 SunDirFogStart;
                vec4 FogColorFogEnd;
            };

            layout(std140) uniform DrawTransform {
                mat4 ModelMatrix;
                vec4 Params;
            };

            layout(location = 0) in vec3 Position;
            layout(location = 1) in vec3 Normal;
            layout(location = 2) in vec4 Color;

            layout(location = 0) out vec4 vColor;
            layout(location = 1) out vec3 vNormal;
            layout(location = 2) out float vCameraDist;
            layout(location = 3) out float vUnlitBoost;

            void main() {
                vec4 camPos = ModelMatrix * vec4(Position, 1.0);
                gl_Position = ViewProj * camPos;
                vColor = Color;
                vNormal = normalize(mat3(ModelMatrix) * Normal);
                vCameraDist = length(camPos.xyz);
                vUnlitBoost = Params.x;
            }
            """;

    private static final String FRAGMENT_SHADER_GLSL = """
            #version 330
            #extension GL_ARB_separate_shader_objects : require

            layout(std140) uniform MapFrame {
                mat4 ViewProj;
                vec4 SunDirFogStart;
                vec4 FogColorFogEnd;
            };

            layout(location = 0) in vec4 vColor;
            layout(location = 1) in vec3 vNormal;
            layout(location = 2) in float vCameraDist;
            layout(location = 3) in float vUnlitBoost;

            layout(location = 0) out vec4 fragColor;

            void main() {
                vec3 n = normalize(vNormal);
                vec3 sunDir = normalize(SunDirFogStart.xyz);
                float ndotl = max(dot(n, sunDir), 0.0);
                float hemi = clamp(n.y * 0.14 + 0.14, 0.0, 0.28);
                float shade = clamp(0.46 + ndotl * 0.56 + hemi + vUnlitBoost, 0.0, 1.25);

                vec3 lit = vColor.rgb * shade;
                float fogStart = SunDirFogStart.w;
                float fogEnd = FogColorFogEnd.w;
                float fogFactor = clamp((vCameraDist - fogStart) / max(1.0, fogEnd - fogStart), 0.0, 1.0);
                vec3 finalRgb = mix(lit, FogColorFogEnd.rgb, fogFactor * fogFactor);
                fragColor = vec4(finalRgb, vColor.a);
            }
            """;

    private final ChunkVramManager vramManager = new ChunkVramManager(new Blaze3dMeshBackend());
    private final Matrix4f scratchViewProj = new Matrix4f();
    private final Matrix4f scratchModel = new Matrix4f();
    private final Matrix3f scratchMarkerMat3 = new Matrix3f();
    private final Vector3f scratchOffset = new Vector3f();
    private final ByteBuffer frameUboBytes =
            ByteBuffer.allocateDirect(MAP_FRAME_UBO_BYTES).order(ByteOrder.nativeOrder());

    private RenderPassLayout passLayout;
    private CompiledRenderPipeline compiledPipeline;
    private TextureTarget renderTarget;
    private GpuSampler blitSampler;

    /**
     * Synchronizes 3D VRAM buffers, renders the 3D terrain + player marker into an offscreen
     * {@link TextureTarget}, and blits it onto {@code guiGraphics}.
     */
    public void renderScene(
            GuiGraphicsExtractor guiGraphics,
            NativeBridge bridge,
            MapCamera camera,
            int dimensionId,
            double playerX,
            double playerY,
            double playerZ,
            float playerYawDeg,
            int guiWidth,
            int guiHeight,
            int framebufferWidth,
            int framebufferHeight
    ) {
        RenderSystem.assertOnRenderThread();
        int targetW = Math.max(1, framebufferWidth);
        int targetH = Math.max(1, framebufferHeight);

        ensurePipelineAndTarget(targetW, targetH);

        this.vramManager.syncFrame(
                bridge,
                dimensionId,
                camera.targetX(),
                camera.targetZ(),
                camera::selectLod,
                ChunkVramManager.DEFAULT_MAX_UPLOADS_PER_FRAME,
                ChunkVramManager.DEFAULT_3D_CHUNK_RADIUS
        );
        GpuMeshHandle markerHandle = this.vramManager.ensurePlayerMarker(bridge);

        GpuDevice device = RenderSystem.getDevice();
        boolean zZeroToOne = device.getDeviceInfo().isZZeroToOne();
        long uboAlign = Math.max(256L, device.getDeviceInfo().limits().minUniformOffsetAlignment());

        // 1. Upload per-frame MapFrame UBO.
        camera.buildViewProjectionMatrix(targetW, targetH, zZeroToOne, this.scratchViewProj);
        float fogStart = Math.max(256.0f, camera.distance() * 2.2f);
        float fogEnd = Math.max(768.0f, camera.distance() * 6.5f + 512.0f);

        this.frameUboBytes.clear();
        this.scratchViewProj.get(0, this.frameUboBytes);
        this.frameUboBytes.position(64);
        this.frameUboBytes.putFloat(0.42f).putFloat(0.82f).putFloat(0.39f).putFloat(fogStart);
        this.frameUboBytes.putFloat(0.055f).putFloat(0.085f).putFloat(0.145f).putFloat(fogEnd);
        this.frameUboBytes.flip();

        CommandEncoder encoder = device.createCommandEncoder();
        TransientMemory transientMem = encoder.transientMemory();
        GpuBufferSlice frameUboSlice =
                transientMem.uploadGpu(this.frameUboBytes, uboAlign, GpuBuffer.USAGE_UNIFORM);

        // 2. Gather drawable entries and pack all DrawTransform UBO slices BEFORE opening RenderPass.
        record DrawItem(GpuBuffer vb, GpuBuffer ib, int indexCount, GpuBufferSlice drawUbo) {
        }
        List<DrawItem> draws = new ArrayList<>(this.vramManager.drawableChunkCount() + 1);
        ByteBuffer drawScratch =
                ByteBuffer.allocateDirect(DRAW_TRANSFORM_UBO_BYTES).order(ByteOrder.nativeOrder());

        for (ChunkDrawEntry entry : this.vramManager.chunkEntries()) {
            if (!entry.isDrawable()) {
                continue;
            }
            GpuMeshHandle handle = entry.handle();
            GpuBuffer vb = (GpuBuffer) handle.vertexResource();
            GpuBuffer ib = (GpuBuffer) handle.indexResource();
            if (vb == null || ib == null || vb.isClosed() || ib.isClosed()) {
                continue;
            }
            camera.chunkRelativeOffset(entry.chunkX(), entry.chunkZ(), this.scratchOffset);
            this.scratchModel.translation(this.scratchOffset);
            writeDrawUbo(drawScratch, this.scratchModel, 0.0f);
            GpuBufferSlice slice = transientMem.uploadGpu(drawScratch, uboAlign, GpuBuffer.USAGE_UNIFORM);
            draws.add(new DrawItem(vb, ib, handle.indexCount(), slice));
        }

        if (markerHandle != null && markerHandle.indexCount() > 0) {
            GpuBuffer vb = (GpuBuffer) markerHandle.vertexResource();
            GpuBuffer ib = (GpuBuffer) markerHandle.indexResource();
            if (vb != null && ib != null && !vb.isClosed() && !ib.isClosed()) {
                camera.worldRelativeOffset(playerX, playerY + 1.2, playerZ, this.scratchOffset);
                camera.playerMarkerTransform(playerYawDeg, this.scratchMarkerMat3);
                this.scratchModel.set(this.scratchMarkerMat3);
                this.scratchModel.setTranslation(this.scratchOffset);
                writeDrawUbo(drawScratch, this.scratchModel, 0.28f);
                GpuBufferSlice slice = transientMem.uploadGpu(drawScratch, uboAlign, GpuBuffer.USAGE_UNIFORM);
                draws.add(new DrawItem(vb, ib, markerHandle.indexCount(), slice));
            }
        }

        // 3. Record RenderPass against our offscreen TextureTarget (Vulkan & OpenGL safe).
        try (RenderPass pass = encoder.createRenderPass(
                () -> "rustmap3d_scene",
                this.passLayout,
                this.renderTarget.getColorTextureView(),
                Optional.of(CLEAR_COLOR),
                this.renderTarget.getDepthTextureView(),
                OptionalDouble.of(1.0)
        )) {
            pass.setPipeline(this.compiledPipeline);
            pass.setViewport(0, 0, targetW, targetH);
            pass.setUniform("MapFrame", frameUboSlice);

            for (DrawItem draw : draws) {
                pass.setUniform("DrawTransform", draw.drawUbo());
                pass.setVertexBuffer(0, draw.vb().slice());
                pass.setIndexBuffer(draw.ib(), IndexType.INT);
                pass.drawIndexed(draw.indexCount(), 1, 0, 0, 0);
            }
        }

        // 4. Composite offscreen 3D map onto GUI using standard Blaze3D blit.
        // NOTE: GuiGraphicsExtractor.blit parameter order is (x0, y0, x1, y1, u0, u1, v0, v1)!
        // OpenGL framebuffers have bottom-left origin while Vulkan render targets have top-left origin.
        float v0 = zZeroToOne ? 0.0f : 1.0f;
        float v1 = zZeroToOne ? 1.0f : 0.0f;
        guiGraphics.blit(
                this.renderTarget.getColorTextureView(),
                this.blitSampler,
                0,
                0,
                Math.max(1, guiWidth),
                Math.max(1, guiHeight),
                0.0f,
                1.0f,
                v0,
                v1
        );
    }

    private static void writeDrawUbo(ByteBuffer buf, Matrix4f model, float unlitBoost) {
        buf.clear();
        model.get(0, buf);
        buf.position(64);
        buf.putFloat(unlitBoost).putFloat(0.0f).putFloat(0.0f).putFloat(0.0f);
        buf.flip();
    }

    private void ensurePipelineAndTarget(int width, int height) {
        GpuDevice device = RenderSystem.getDevice();
        if (this.passLayout == null) {
            this.passLayout = RenderPassLayout.simple(
                    "rustmap3d_3d",
                    GpuFormat.RGBA8_UNORM,
                    1,
                    GpuFormat.D32_FLOAT
            );
        }
        if (this.compiledPipeline == null) {
            VertexFormat vertexFormat = VertexFormat.builder(28)
                    .addAttribute("Position", GpuFormat.RGB32_FLOAT)
                    .addAttribute("Normal", GpuFormat.RGB32_FLOAT)
                    .addAttribute("Color", GpuFormat.RGBA8_UNORM)
                    .build();

            BindGroupLayout uniformsLayout = BindGroupLayout.builder()
                    .withUniform("MapFrame", UniformType.UNIFORM_BUFFER)
                    .withUniform("DrawTransform", UniformType.UNIFORM_BUFFER)
                    .build();

            RenderPipeline pipeline = RenderPipeline.builder()
                    .withLocation(PIPELINE_ID)
                    .withVertexShader(VERTEX_SHADER_ID)
                    .withFragmentShader(FRAGMENT_SHADER_ID)
                    .withBindGroupLayout(uniformsLayout)
                    .withVertexBinding(0, vertexFormat)
                    .withPrimitiveTopology(PrimitiveTopology.TRIANGLES)
                    .withPolygonMode(PolygonMode.FILL)
                    .withCull(true)
                    .withColorTargetState(new ColorTargetState(BlendFunction.TRANSLUCENT))
                    .withDepthStencilState(new DepthStencilState(CompareOp.LESS_THAN_OR_EQUAL, true))
                    .build();

            ShaderSource inlineShaders = new ShaderSource() {
                @Override
                public String getShader(Identifier id, ShaderType type) {
                    return type == ShaderType.VERTEX ? VERTEX_SHADER_GLSL : FRAGMENT_SHADER_GLSL;
                }

                @Override
                public CachedIncludeSource getInclude(Identifier id) {
                    return null;
                }

                @Override
                public void close() {
                    // Nothing to release for inline strings.
                }
            };

            this.compiledPipeline = RenderSystem.getPipelineBuilder()
                    .compilePipeline(pipeline, this.passLayout.subpass(0), inlineShaders)
                    .finishCompile();
        }
        if (this.blitSampler == null) {
            this.blitSampler = device.createSampler(
                    AddressMode.CLAMP_TO_EDGE,
                    AddressMode.CLAMP_TO_EDGE,
                    FilterMode.LINEAR,
                    FilterMode.LINEAR,
                    1,
                    OptionalDouble.empty()
            );
        }
        if (this.renderTarget == null) {
            this.renderTarget = new TextureTarget(
                    "rustmap3d_3d_target",
                    width,
                    height,
                    GpuFormat.RGBA8_UNORM,
                    GpuFormat.D32_FLOAT
            );
        } else if (this.renderTarget.width != width || this.renderTarget.height != height) {
            this.renderTarget.resize(width, height);
        }
    }

    public int drawableChunkCount() {
        return this.vramManager.drawableChunkCount();
    }

    public long totalTriangles() {
        return this.vramManager.totalTriangles();
    }

    /** Releases all chunk GPU buffers safely on the render thread (e.g. on world disconnect). */
    public void releaseWorldVram() {
        if (RenderSystem.isOnRenderThread()) {
            this.vramManager.releaseChunkMeshes();
        } else {
            Minecraft.getInstance().execute(this.vramManager::releaseChunkMeshes);
        }
    }

    @Override
    public void close() {
        if (RenderSystem.isOnRenderThread()) {
            closeOnRenderThread();
        } else {
            Minecraft.getInstance().execute(this::closeOnRenderThread);
        }
    }

    private void closeOnRenderThread() {
        this.vramManager.close();
        if (this.renderTarget != null) {
            this.renderTarget.destroyBuffers();
            this.renderTarget = null;
        }
        if (this.blitSampler != null) {
            this.blitSampler.close();
            this.blitSampler = null;
        }
        if (this.compiledPipeline != null) {
            this.compiledPipeline.close();
            this.compiledPipeline = null;
        }
        this.passLayout = null;
    }
}
