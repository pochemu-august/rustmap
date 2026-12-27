package io.github.pochemuaugust.rustmap3d.client.render;

import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.commands.CommandEncoder;
import com.mojang.renderpearl.api.device.GpuDevice;
import com.mojang.renderpearl.api.textures.AddressMode;
import com.mojang.renderpearl.api.textures.FilterMode;
import com.mojang.renderpearl.api.textures.GpuSampler;
import com.mojang.renderpearl.api.textures.GpuTexture;
import com.mojang.renderpearl.api.textures.GpuTextureView;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import java.nio.ByteBuffer;
import java.util.OptionalDouble;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;

/**
 * Native RenderPearl/Blaze3D 2D top-down world map renderer (compatible with both Vulkan and
 * OpenGL).
 *
 * <p>Rust renders the RGBA8 map image in parallel ({@code rayon}) directly into a reusable
 * off-heap {@link ByteBuffer}, which is uploaded to a {@link GpuTexture} via
 * {@link CommandEncoder#writeToTexture} and blitted onto the GUI via
 * {@link GuiGraphicsExtractor#blit}.
 */
@Environment(EnvType.CLIENT)
public final class Map2dRenderer implements AutoCloseable {
    private static final int MAX_TEXTURE_DIM = 960;

    private GpuTexture texture;
    private GpuTextureView textureView;
    private GpuSampler sampler;
    private ByteBuffer pixelBuffer;
    private int texWidth;
    private int texHeight;

    /**
     * Renders the 2D top-down map centered on {@code (camera.targetX(), camera.targetZ())} and
     * blits it to fill {@code (0, 0, guiWidth, guiHeight)}.
     *
     * @return effective blocks-per-GUI-pixel scale (used for screen-space marker projection &amp; drag)
     */
    public double render2d(
            GuiGraphicsExtractor guiGraphics,
            NativeBridge bridge,
            MapCamera camera,
            int dimensionId,
            int guiWidth,
            int guiHeight
    ) {
        RenderSystem.assertOnRenderThread();
        int safeGuiW = Math.max(1, guiWidth);
        int safeGuiH = Math.max(1, guiHeight);

        int desiredW = safeGuiW;
        int desiredH = safeGuiH;
        if (desiredW > MAX_TEXTURE_DIM || desiredH > MAX_TEXTURE_DIM) {
            double scale = Math.min(
                    (double) MAX_TEXTURE_DIM / desiredW,
                    (double) MAX_TEXTURE_DIM / desiredH
            );
            desiredW = Math.max(1, (int) Math.round(desiredW * scale));
            desiredH = Math.max(1, (int) Math.round(desiredH * scale));
        }

        ensureResources(desiredW, desiredH);

        float texBpp = camera.blocksPerPixel2d(this.texHeight);
        this.pixelBuffer.clear();
        bridge.render2dMap(
                dimensionId,
                camera.targetX(),
                camera.targetZ(),
                texBpp,
                this.texWidth,
                this.texHeight,
                this.pixelBuffer
        );
        this.pixelBuffer.position(0);
        this.pixelBuffer.limit(this.texWidth * this.texHeight * 4);

        CommandEncoder encoder = RenderSystem.getDevice().createCommandEncoder();
        encoder.writeToTexture(
                this.texture,
                this.pixelBuffer,
                0,
                0,
                0,
                0,
                this.texWidth,
                this.texHeight
        );

        guiGraphics.blit(
                this.textureView,
                this.sampler,
                0,
                0,
                safeGuiW,
                safeGuiH,
                0.0f,
                0.0f,
                1.0f,
                1.0f
        );

        return (double) texBpp * ((double) this.texHeight / safeGuiH);
    }

    private void ensureResources(int width, int height) {
        GpuDevice device = RenderSystem.getDevice();
        if (this.sampler == null) {
            this.sampler = device.createSampler(
                    AddressMode.CLAMP_TO_EDGE,
                    AddressMode.CLAMP_TO_EDGE,
                    FilterMode.NEAREST,
                    FilterMode.NEAREST,
                    1,
                    OptionalDouble.empty()
            );
        }
        if (this.texture != null && this.texWidth == width && this.texHeight == height) {
            return;
        }
        releaseTexture();
        this.texWidth = width;
        this.texHeight = height;
        this.pixelBuffer = ByteBuffer.allocateDirect(width * height * 4);
        this.texture = device.createTexture(
                "rustmap3d_2d_map",
                GpuTexture.USAGE_COPY_DST | GpuTexture.USAGE_TEXTURE_BINDING,
                GpuFormat.RGBA8_UNORM,
                width,
                height,
                1,
                1
        );
        this.textureView = device.createTextureView(this.texture);
    }

    private void releaseTexture() {
        if (this.textureView != null) {
            this.textureView.close();
            this.textureView = null;
        }
        if (this.texture != null && !this.texture.isClosed()) {
            this.texture.close();
            this.texture = null;
        }
        this.texWidth = 0;
        this.texHeight = 0;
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
        releaseTexture();
        if (this.sampler != null) {
            this.sampler.close();
            this.sampler = null;
        }
        this.pixelBuffer = null;
    }
}
