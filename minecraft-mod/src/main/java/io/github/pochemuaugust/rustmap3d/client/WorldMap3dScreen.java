package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import com.mojang.blaze3d.platform.Window;
import io.github.pochemuaugust.rustmap3d.bridge.CacheStats;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap3d.client.render.Map3dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.MapCamera;
import java.util.Locale;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphics;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import org.lwjgl.glfw.GLFW;

/**
 * Fullscreen interactive 3D world map overlay (opened and closed via {@code M}).
 *
 * <ul>
 *   <li><b>Left mouse drag:</b> Orbit rotation (yaw / pitch).</li>
 *   <li><b>Right or Middle mouse drag / WASD / Arrow keys:</b> Smooth horizontal panning.</li>
 *   <li><b>Scroll wheel / Q / E / + / -:</b> Exponential zoom.</li>
 *   <li><b>R / Space / Home:</b> Re-center camera on player and reset default orientation.</li>
 * </ul>
 */
@Environment(EnvType.CLIENT)
public final class WorldMap3dScreen extends Screen {
    private static final double ORBIT_SENSITIVITY_DEG_PER_PX = 0.42;
    private static final double KEY_PAN_BLOCKS_PER_SEC_FACTOR = 1.15;
    private static final double KEY_ZOOM_PER_SEC = 2.4;

    private final NativeBridge bridge;
    private final Map3dRenderer renderer;
    private final MapCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private long lastFrameNanos;

    public WorldMap3dScreen(
            NativeBridge bridge,
            Map3dRenderer renderer,
            MapCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey
    ) {
        super(Component.translatable("screen.rustmap3d.title"));
        this.bridge = bridge;
        this.renderer = renderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
    }

    @Override
    protected void init() {
        super.init();
        this.lastFrameNanos = System.nanoTime();
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }

    @Override
    public void renderBackground(GuiGraphics guiGraphics, int mouseX, int mouseY, float partialTick) {
        // Stylized deep-slate atmospheric backdrop (avoids vanilla Gaussian blur shader overhead).
        guiGraphics.fillGradient(0, 0, this.width, this.height, 0xF00B111E, 0xF6131D30);
    }

    @Override
    public void render(GuiGraphics guiGraphics, int mouseX, int mouseY, float partialTick) {
        long now = System.nanoTime();
        double dt = Math.min(0.1, Math.max(0.0, (now - this.lastFrameNanos) * 1.0e-9));
        this.lastFrameNanos = now;

        Minecraft mc = this.minecraft;
        if (mc == null || mc.player == null || mc.level == null) {
            onClose();
            return;
        }

        pollContinuousKeyboardNavigation(mc.getWindow(), dt);

        // 1. Draw the 2D sky backdrop and flush pending GuiGraphics batches BEFORE touching raw GL.
        renderBackground(guiGraphics, mouseX, mouseY, partialTick);
        guiGraphics.flush();

        // 2. Sync live player state and render the 3D scene inside GlStateGuard.
        LocalPlayer player = mc.player;
        ClientLevel level = mc.level;
        String dimKey = level.dimension().location().toString();
        int dimId = LoadedChunkExtractor.resolveDimensionId(this.bridge, dimKey);

        double px = player.getX();
        double py = player.getY();
        double pz = player.getZ();
        float pYaw = player.getYRot();
        float pPitch = player.getXRot();
        PlayerInfo playerInfo = this.bridge.updatePlayer(px, py, pz, pYaw, pPitch, dimId);

        Window window = mc.getWindow();
        this.renderer.renderScene(
                this.bridge,
                this.camera,
                dimId,
                px,
                py,
                pz,
                pYaw,
                window.getWidth(),
                window.getHeight()
        );

        // 3. Vanilla GL state has been restored by GlStateGuard; render crisp 2D HUD overlays.
        renderHudOverlay(guiGraphics, dimKey, playerInfo);
    }

    private void renderHudOverlay(GuiGraphics guiGraphics, String dimKey, PlayerInfo info) {
        CacheStats stats = this.bridge.cacheStats();
        int vramChunks = this.renderer.drawableChunkCount();
        long tris = this.renderer.totalTriangles();
        int pending = this.extractor.pendingCount();

        // Top translucent status bar
        guiGraphics.fill(0, 0, this.width, 28, 0xB8080C14);
        String topLeft = String.format(
                Locale.ROOT,
                "RustMap3D [%s]  XYZ: %d, %d, %d  Chunk: (%d, %d)  Facing: %s",
                dimKey,
                info.blockX(),
                info.blockY(),
                info.blockZ(),
                info.chunkX(),
                info.chunkZ(),
                info.facingName()
        );
        String topRight = String.format(
                Locale.ROOT,
                "Chunks: %d VRAM / %d Cache (+%d q) | Tris: %,d | Zoom: %.0fm",
                vramChunks,
                stats.cachedChunks(),
                pending,
                tris,
                this.camera.distance()
        );

        guiGraphics.drawString(this.font, topLeft, 10, 10, 0xFFE6EEF8, true);
        int rightWidth = this.font.width(topRight);
        if (16 + this.font.width(topLeft) + rightWidth < this.width) {
            guiGraphics.drawString(this.font, topRight, this.width - rightWidth - 10, 10, 0xFF9AC4F8, true);
        }

        // Bottom controls hint bar
        guiGraphics.fill(0, this.height - 22, this.width, this.height, 0xB8080C14);
        Component controls = Component.translatable("screen.rustmap3d.controls");
        int controlsX = Math.max(10, (this.width - this.font.width(controls)) / 2);
        guiGraphics.drawString(this.font, controls, controlsX, this.height - 15, 0xFFC8D6E8, true);
    }

    private void pollContinuousKeyboardNavigation(Window window, double dt) {
        if (dt <= 0.0) {
            return;
        }
        long handle = window.getWindow();
        double speed = this.camera.distance() * KEY_PAN_BLOCKS_PER_SEC_FACTOR * dt;

        double fwd = 0.0;
        double right = 0.0;
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_W)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_UP)) {
            fwd += speed;
        }
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_S)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_DOWN)) {
            fwd -= speed;
        }
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_D)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_RIGHT)) {
            right += speed;
        }
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_A)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_LEFT)) {
            right -= speed;
        }
        if (fwd != 0.0 || right != 0.0) {
            this.camera.panHorizontal(fwd, right);
        }

        double zoomDelta = 0.0;
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_E)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_EQUAL)) {
            zoomDelta += KEY_ZOOM_PER_SEC * dt;
        }
        if (InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_Q)
                || InputConstants.isKeyDown(handle, GLFW.GLFW_KEY_MINUS)) {
            zoomDelta -= KEY_ZOOM_PER_SEC * dt;
        }
        if (zoomDelta != 0.0) {
            this.camera.zoom(zoomDelta);
        }
    }

    @Override
    public boolean mouseDragged(double mouseX, double mouseY, int button, double dragX, double dragY) {
        if (button == GLFW.GLFW_MOUSE_BUTTON_LEFT) {
            this.camera.orbit(dragX * ORBIT_SENSITIVITY_DEG_PER_PX, dragY * ORBIT_SENSITIVITY_DEG_PER_PX);
            return true;
        }
        if (button == GLFW.GLFW_MOUSE_BUTTON_RIGHT || button == GLFW.GLFW_MOUSE_BUTTON_MIDDLE) {
            this.camera.panScreenDrag(dragX, dragY, this.height);
            return true;
        }
        return super.mouseDragged(mouseX, mouseY, button, dragX, dragY);
    }

    @Override
    public boolean mouseScrolled(double mouseX, double mouseY, double scrollX, double scrollY) {
        if (scrollY != 0.0) {
            this.camera.zoom(scrollY);
            return true;
        }
        return super.mouseScrolled(mouseX, mouseY, scrollX, scrollY);
    }

    @Override
    public boolean keyPressed(int keyCode, int scanCode, int modifiers) {
        if (this.toggleMapKey != null && this.toggleMapKey.matches(keyCode, scanCode)) {
            onClose();
            return true;
        }
        if (keyCode == GLFW.GLFW_KEY_R
                || keyCode == GLFW.GLFW_KEY_SPACE
                || keyCode == GLFW.GLFW_KEY_HOME) {
            if (this.minecraft != null && this.minecraft.player != null) {
                LocalPlayer p = this.minecraft.player;
                this.camera.centerOn(p.getX(), p.getY(), p.getZ());
                if (keyCode == GLFW.GLFW_KEY_R) {
                    this.camera.resetOrientation();
                }
            }
            return true;
        }
        return super.keyPressed(keyCode, scanCode, modifiers);
    }
}
