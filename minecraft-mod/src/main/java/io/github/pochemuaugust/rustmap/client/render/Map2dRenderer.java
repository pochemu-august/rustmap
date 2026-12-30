package io.github.pochemuaugust.rustmap.client.render;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.commands.CommandEncoder;
import com.mojang.renderpearl.api.device.GpuDevice;
import com.mojang.renderpearl.api.textures.AddressMode;
import com.mojang.renderpearl.api.textures.FilterMode;
import com.mojang.renderpearl.api.textures.GpuSampler;
import com.mojang.renderpearl.api.textures.GpuTexture;
import com.mojang.renderpearl.api.textures.GpuTextureView;
import io.github.pochemuaugust.rustmap.bridge.CacheStats;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import java.nio.ByteBuffer;
import java.util.OptionalDouble;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.renderer.texture.ExternalTextureProvider;
import net.minecraft.client.renderer.texture.TextureResources;
import net.minecraft.resources.Identifier;

/**
 * Native Minecraft 26.4.1 2D infinite seed-map renderer (compatible with both Vulkan and OpenGL).
 *
 * <p>Uses Minecraft's standard {@link NativeImage} + {@link ExternalTextureProvider} registered in
 * {@link net.minecraft.client.renderer.texture.TextureManager}. Rust renders the visible biome
 * tiles and optional explored-chunk overlay in parallel ({@code rayon}) directly into
 * {@link NativeImage#getPixelBytes()}, then a crisp, anti-aliased vector chevron arrow for the
 * player is rasterized in screen-constant pixel size before uploading via
 * {@link NativeImage#writeToGpuTexture}.
 */
@Environment(EnvType.CLIENT)
public final class Map2dRenderer implements AutoCloseable {
    private static final int MAX_TEXTURE_DIM = 800;
    private static final Identifier TEXTURE_ID =
            Identifier.fromNamespaceAndPath("rustmap", "dynamic/map_2d");

    private NativeImage image;
    private GpuTexture texture;
    private GpuTextureView textureView;
    private GpuSampler sampler;
    private int texWidth;
    private int texHeight;
    private boolean registeredInManager;

    // Frame dirty-check state: skip redundant CPU render + GPU texture upload when map is static.
    private boolean hasRenderedFrame;
    private int lastDimId = Integer.MIN_VALUE;
    private double lastCenterX = Double.NaN;
    private double lastCenterZ = Double.NaN;
    private float lastTexBpp = Float.NaN;
    private int lastOverlayFlags = Integer.MIN_VALUE;
    private double lastPlayerX = Double.NaN;
    private double lastPlayerZ = Double.NaN;
    private float lastPlayerYaw = Float.NaN;
    private int lastCachedChunks = -1;
    private int lastCachedTiles = -1;

    /**
     * Renders the infinite 2D biome atlas + optional real-chunk overlay + rotated vector player
     * arrow, blits it across {@code (0, 0, guiWidth, guiHeight)}, and returns the latest native
     * {@link CacheStats} snapshot for this frame.
     */
    public CacheStats render2d(
            GuiGraphicsExtractor guiGraphics,
            NativeBridge bridge,
            Map2dCamera camera,
            int dimensionId,
            int overlayFlags,
            double playerX,
            double playerZ,
            float playerYawDeg,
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

        // Convert GUI blocks-per-pixel into texture blocks-per-pixel so visual scale is identical.
        double texToGui = (double) safeGuiH / this.texHeight;
        float texBpp = (float) Math.max(0.05, camera.blocksPerPixel() * texToGui);

        CacheStats stats = bridge.cacheStats();
        boolean needsRedraw = !this.hasRenderedFrame
                || stats.pendingTiles() > 0
                || dimensionId != this.lastDimId
                || Double.compare(camera.centerX(), this.lastCenterX) != 0
                || Double.compare(camera.centerZ(), this.lastCenterZ) != 0
                || Float.compare(texBpp, this.lastTexBpp) != 0
                || overlayFlags != this.lastOverlayFlags
                || Math.abs(playerX - this.lastPlayerX) > 0.05
                || Math.abs(playerZ - this.lastPlayerZ) > 0.05
                || Math.abs(playerYawDeg - this.lastPlayerYaw) > 0.25f
                || stats.cachedChunks() != this.lastCachedChunks
                || stats.cachedTiles() != this.lastCachedTiles;

        if (needsRedraw) {
            ByteBuffer pixelBytes = this.image.getPixelBytes();
            pixelBytes.clear();
            bridge.render2dMap(
                    dimensionId,
                    camera.centerX(),
                    camera.centerZ(),
                    texBpp,
                    this.texWidth,
                    this.texHeight,
                    overlayFlags,
                    pixelBytes
            );

            // Draw crisp anti-aliased vector player chevron in constant texture-pixel size.
            double playerTexX = this.texWidth * 0.5 + (playerX - camera.centerX()) / texBpp;
            double playerTexY = this.texHeight * 0.5 + (playerZ - camera.centerZ()) / texBpp;
            drawVectorPlayerArrow(pixelBytes, this.texWidth, this.texHeight, playerTexX, playerTexY, playerYawDeg);

            CommandEncoder encoder = RenderSystem.getDevice().createCommandEncoder();
            this.image.writeToGpuTexture(encoder, this.texture);

            CacheStats postStats = bridge.cacheStats();
            this.hasRenderedFrame = true;
            this.lastDimId = dimensionId;
            this.lastCenterX = camera.centerX();
            this.lastCenterZ = camera.centerZ();
            this.lastTexBpp = texBpp;
            this.lastOverlayFlags = overlayFlags;
            this.lastPlayerX = playerX;
            this.lastPlayerZ = playerZ;
            this.lastPlayerYaw = playerYawDeg;
            this.lastCachedChunks = postStats.cachedChunks();
            this.lastCachedTiles = postStats.cachedTiles();
            stats = postStats;
        }

        // NOTE: GuiGraphicsExtractor.blit parameter order is (x0, y0, x1, y1, u0, u1, v0, v1).
        guiGraphics.blit(
                this.textureView,
                this.sampler,
                0,
                0,
                safeGuiW,
                safeGuiH,
                0.0f,
                1.0f,
                0.0f,
                1.0f
        );
        return stats;
    }

    /**
     * Rasterizes a crisp, anti-aliased Xaero-style chevron arrow rotated smoothly to any yaw
     * ({@code 0..360°}) with a dark outline so it remains legible over any biome or build.
     */
    private static void drawVectorPlayerArrow(
            ByteBuffer rgba,
            int width,
            int height,
            double cx,
            double cy,
            float yawDeg
    ) {
        final double radius = 14.0;
        if (cx < -radius || cx > width + radius || cy < -radius || cy > height + radius) {
            return;
        }

        // Minecraft yaw=0 faces +Z (South / down on North-up map); yaw=90 faces -X (West / left).
        double rad = Math.toRadians(yawDeg);
        double fwdX = -Math.sin(rad);
        double fwdY = Math.cos(rad);
        double rightX = -fwdY;
        double rightY = fwdX;

        // Chevron polygon in local arrow pixels (u = right, v = forward):
        // Tip (0, +9.0), Right wing (+6.4, -6.4), Inner notch (0, -2.6), Left wing (-6.4, -6.4).
        final double tipU = 0.0;
        final double tipV = 9.0;
        final double rWingU = 6.4;
        final double rWingV = -6.4;
        final double notchU = 0.0;
        final double notchV = -2.6;
        final double lWingU = -6.4;
        final double lWingV = -6.4;

        int minX = Math.max(0, (int) Math.floor(cx - radius));
        int maxX = Math.min(width - 1, (int) Math.ceil(cx + radius));
        int minY = Math.max(0, (int) Math.floor(cy - radius));
        int maxY = Math.min(height - 1, (int) Math.ceil(cy + radius));

        for (int py = minY; py <= maxY; py++) {
            double dy = (py + 0.5) - cy;
            for (int px = minX; px <= maxX; px++) {
                double dx = (px + 0.5) - cx;
                double u = dx * rightX + dy * rightY;
                double v = dx * fwdX + dy * fwdY;

                // Exact signed distance to the union of the left & right chevron halves.
                double dRight = sdTriangle(u, v, tipU, tipV, rWingU, rWingV, notchU, notchV);
                double dLeft = sdTriangle(u, v, tipU, tipV, notchU, notchV, lWingU, lWingV);
                double sdf = Math.min(dRight, dLeft);

                if (sdf > 2.3) {
                    continue;
                }

                // Bright crimson-white fill with subtle left/right 3D bevel + crisp dark outline.
                double fillR = u >= 0.0 ? 255.0 : 234.0;
                double fillG = u >= 0.0 ? 255.0 : 242.0;
                double fillB = 255.0;
                if (v > 3.5) {
                    // Accent red nose tip for instant heading recognition.
                    fillR = 255.0;
                    fillG = 74.0;
                    fillB = 64.0;
                }

                double outlineR = 12.0;
                double outlineG = 16.0;
                double outlineB = 24.0;

                double srcR;
                double srcG;
                double srcB;
                double alpha;

                if (sdf <= -0.4) {
                    srcR = fillR;
                    srcG = fillG;
                    srcB = fillB;
                    alpha = 1.0;
                } else if (sdf <= 0.4) {
                    // Smooth transition from fill to dark outline.
                    double t = (sdf + 0.4) / 0.8;
                    srcR = fillR + (outlineR - fillR) * t;
                    srcG = fillG + (outlineG - fillG) * t;
                    srcB = fillB + (outlineB - fillB) * t;
                    alpha = 1.0;
                } else if (sdf <= 1.5) {
                    srcR = outlineR;
                    srcG = outlineG;
                    srcB = outlineB;
                    alpha = 1.0;
                } else {
                    // Anti-aliased outer edge (1.5 .. 2.3).
                    srcR = outlineR;
                    srcG = outlineG;
                    srcB = outlineB;
                    alpha = Math.max(0.0, 1.0 - (sdf - 1.5) / 0.8);
                }

                int off = (py * width + px) * 4;
                if (alpha >= 0.999) {
                    rgba.put(off, (byte) srcR);
                    rgba.put(off + 1, (byte) srcG);
                    rgba.put(off + 2, (byte) srcB);
                    rgba.put(off + 3, (byte) 255);
                } else if (alpha > 0.001) {
                    double dstR = Byte.toUnsignedInt(rgba.get(off));
                    double dstG = Byte.toUnsignedInt(rgba.get(off + 1));
                    double dstB = Byte.toUnsignedInt(rgba.get(off + 2));
                    rgba.put(off, (byte) (dstR + (srcR - dstR) * alpha));
                    rgba.put(off + 1, (byte) (dstG + (srcG - dstG) * alpha));
                    rgba.put(off + 2, (byte) (dstB + (srcB - dstB) * alpha));
                    rgba.put(off + 3, (byte) 255);
                }
            }
        }
    }

    /** Exact 2D signed distance from point {@code (px, py)} to triangle {@code (ax,ay)-(bx,by)-(cx,cy)}. */
    private static double sdTriangle(
            double px, double py,
            double ax, double ay,
            double bx, double by,
            double cx, double cy
    ) {
        double e0x = bx - ax;
        double e0y = by - ay;
        double e1x = cx - bx;
        double e1y = cy - by;
        double e2x = ax - cx;
        double e2y = ay - cy;

        double v0x = px - ax;
        double v0y = py - ay;
        double v1x = px - bx;
        double v1y = py - by;
        double v2x = px - cx;
        double v2y = py - cy;

        double t0 = clamp01((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y));
        double pq0x = v0x - e0x * t0;
        double pq0y = v0y - e0y * t0;

        double t1 = clamp01((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y));
        double pq1x = v1x - e1x * t1;
        double pq1y = v1y - e1y * t1;

        double t2 = clamp01((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y));
        double pq2x = v2x - e2x * t2;
        double pq2y = v2y - e2y * t2;

        double s = Math.signum(e0x * e2y - e0y * e2x);
        double d0 = pq0x * pq0x + pq0y * pq0y;
        double d1 = pq1x * pq1x + pq1y * pq1y;
        double d2 = pq2x * pq2x + pq2y * pq2y;
        double minDistSq = Math.min(d0, Math.min(d1, d2));

        double c0 = s * (v0x * e0y - v0y * e0x);
        double c1 = s * (v1x * e1y - v1y * e1x);
        double c2 = s * (v2x * e2y - v2y * e2x);
        double insideSign = Math.min(c0, Math.min(c1, c2));

        return -Math.sqrt(minDistSq) * Math.signum(insideSign);
    }

    private static double clamp01(double v) {
        return Math.max(0.0, Math.min(1.0, v));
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
        if (this.texture != null
                && !this.texture.isClosed()
                && this.image != null
                && !this.image.isClosed()
                && this.texWidth == width
                && this.texHeight == height) {
            return;
        }
        releaseTexture();
        this.texWidth = width;
        this.texHeight = height;
        this.image = new NativeImage(NativeImage.Format.RGBA, width, height, false);
        this.texture = device.createTexture(
                "rustmap_2d_map",
                GpuTexture.USAGE_COPY_DST | GpuTexture.USAGE_TEXTURE_BINDING,
                GpuFormat.RGBA8_UNORM,
                width,
                height,
                1,
                1
        );
        this.textureView = device.createTextureView(this.texture);

        Minecraft mc = Minecraft.getInstance();
        if (mc != null && mc.getTextureManager() != null) {
            mc.getTextureManager().registerProvider(
                    TEXTURE_ID,
                    new ExternalTextureProvider(new TextureResources(this.texture, this.textureView, this.sampler))
            );
            this.registeredInManager = true;
        }
    }

    private void releaseTexture() {
        if (this.registeredInManager) {
            Minecraft mc = Minecraft.getInstance();
            if (mc != null && mc.getTextureManager() != null) {
                mc.getTextureManager().release(TEXTURE_ID);
            }
            this.registeredInManager = false;
        }
        if (this.textureView != null) {
            this.textureView.close();
            this.textureView = null;
        }
        if (this.texture != null && !this.texture.isClosed()) {
            this.texture.close();
            this.texture = null;
        }
        if (this.image != null && !this.image.isClosed()) {
            this.image.close();
            this.image = null;
        }
        this.texWidth = 0;
        this.texHeight = 0;
        this.hasRenderedFrame = false;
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
    }
}
