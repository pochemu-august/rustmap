package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import com.mojang.blaze3d.platform.Window;
import io.github.pochemuaugust.rustmap3d.bridge.CacheStats;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap3d.client.render.Map2dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.Map3dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.MapCamera;
import java.util.Locale;
import java.util.OptionalLong;
import java.util.function.Consumer;
import java.util.function.IntConsumer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Fullscreen interactive 2D / 3D world map overlay (opened and closed via {@code M}).
 *
 * <ul>
 *   <li><b>2D / 3D button (or {@code V}):</b> Switches seamlessly between fast top-down 2D seed
 *       overview and full 3D perspective terrain with LOD.</li>
 *   <li><b>Radius button:</b> Cycles speculative generation radius ({@code 32 / 64 / 96 / 128}
 *       chunks).</li>
 *   <li><b>Seed input + Apply:</b> Pre-filled automatically in singleplayer; editable on
 *       multiplayer servers (accepts 64-bit integer or Java string hash).</li>
 *   <li><b>Left drag:</b> Pan in 2D mode, orbit in 3D mode. <b>Right/Middle drag / WASD:</b> Pan.</li>
 *   <li><b>Scroll / Q / E / + / -:</b> Zoom. <b>R / Space / Home:</b> Center on player.</li>
 * </ul>
 */
@Environment(EnvType.CLIENT)
public final class WorldMap3dScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMap3dClient.MOD_ID);
    private static final double ORBIT_SENSITIVITY_DEG_PER_PX = 0.42;
    private static final double KEY_PAN_BLOCKS_PER_SEC_FACTOR = 1.15;
    private static final double KEY_ZOOM_PER_SEC = 2.4;
    private static final int[] RADIUS_PRESETS = {32, 64, 96, 128};
    private static final int SPECULATIVE_CHUNKS_PER_FRAME_2D = 256;
    private static final int SPECULATIVE_CHUNKS_PER_FRAME_3D = 96;

    private final NativeBridge bridge;
    private final Map2dRenderer map2dRenderer;
    private final Map3dRenderer map3dRenderer;
    private final MapCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private final Consumer<Boolean> onModeChanged;
    private final IntConsumer onRadiusChanged;
    private final Consumer<OptionalLong> onSeedChanged;

    private boolean mode2d;
    private int speculativeRadius;
    private OptionalLong activeSeed;
    private double lastGuiBlocksPerPixel = 1.0;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";

    private Button modeButton;
    private Button radiusButton;
    private EditBox seedBox;

    public WorldMap3dScreen(
            NativeBridge bridge,
            Map2dRenderer map2dRenderer,
            Map3dRenderer map3dRenderer,
            MapCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey,
            boolean initialMode2d,
            int initialRadius,
            OptionalLong initialSeed,
            Consumer<Boolean> onModeChanged,
            IntConsumer onRadiusChanged,
            Consumer<OptionalLong> onSeedChanged
    ) {
        super(Component.translatable("screen.rustmap3d.title"));
        this.bridge = bridge;
        this.map2dRenderer = map2dRenderer;
        this.map3dRenderer = map3dRenderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
        this.mode2d = initialMode2d;
        this.speculativeRadius = initialRadius;
        this.activeSeed = initialSeed;
        this.onModeChanged = onModeChanged;
        this.onRadiusChanged = onRadiusChanged;
        this.onSeedChanged = onSeedChanged;
    }

    @Override
    protected void init() {
        super.init();
        this.lastFrameNanos = System.nanoTime();

        int y = 32;
        int x = 10;

        this.modeButton = addRenderableWidget(
                Button.builder(modeButtonLabel(), btn -> toggleViewMode())
                        .bounds(x, y, 76, 20)
                        .build()
        );
        x += 80;

        this.radiusButton = addRenderableWidget(
                Button.builder(radiusButtonLabel(), btn -> cycleSpeculativeRadius())
                        .bounds(x, y, 92, 20)
                        .build()
        );
        x += 96;

        this.seedBox = new EditBox(
                this.font,
                x,
                y + 1,
                148,
                18,
                Component.translatable("screen.rustmap3d.seed_hint")
        );
        this.seedBox.setMaxLength(32);
        this.seedBox.setHint(Component.translatable("screen.rustmap3d.seed_hint"));
        if (this.activeSeed.isPresent()) {
            this.seedBox.setValue(Long.toString(this.activeSeed.getAsLong()));
        }
        addRenderableWidget(this.seedBox);
        x += 152;

        addRenderableWidget(
                Button.builder(Component.translatable("screen.rustmap3d.apply_seed"), btn -> applySeedFromBox())
                        .bounds(x, y, 54, 20)
                        .build()
        );
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor guiGraphics) {
        guiGraphics.fillGradient(0, 0, this.width, this.height, 0xF00B111E, 0xF6131D30);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor guiGraphics) {
        long now = System.nanoTime();
        double dt = Math.min(0.1, Math.max(0.0, (now - this.lastFrameNanos) * 1.0e-9));
        this.lastFrameNanos = now;

        Minecraft mc = this.minecraft;
        if (mc == null || mc.player == null || mc.level == null) {
            onClose();
            return;
        }

        if (this.seedBox == null || !this.seedBox.isFocused()) {
            pollContinuousKeyboardNavigation(dt);
        }

        LocalPlayer player = mc.player;
        ClientLevel level = mc.level;
        String dimKey = level.dimension().identifier().toString();
        int dimId = LoadedChunkExtractor.resolveDimensionId(this.bridge, dimKey);

        double px = player.getX();
        double py = player.getY();
        double pz = player.getZ();
        float pYaw = player.getYRot();
        float pPitch = player.getXRot();
        PlayerInfo playerInfo = this.bridge.updatePlayer(px, py, pz, pYaw, pPitch, dimId);

        // Incrementally fill speculative terrain around the current camera focus.
        int camChunkX = ((int) Math.floor(this.camera.targetX())) >> 4;
        int camChunkZ = ((int) Math.floor(this.camera.targetZ())) >> 4;
        int specBudget = this.mode2d ? SPECULATIVE_CHUNKS_PER_FRAME_2D : SPECULATIVE_CHUNKS_PER_FRAME_3D;
        this.bridge.updateSpeculative(dimId, camChunkX, camChunkZ, specBudget);

        // 1. Render either 2D top-down map or 3D RenderPearl scene onto the GUI.
        try {
            if (this.mode2d) {
                this.lastGuiBlocksPerPixel = this.map2dRenderer.render2d(
                        guiGraphics,
                        this.bridge,
                        this.camera,
                        dimId,
                        this.width,
                        this.height
                );
                draw2dPlayerMarker(guiGraphics, px, pz, pYaw);
            } else {
                Window window = mc.getWindow();
                this.map3dRenderer.renderScene(
                        guiGraphics,
                        this.bridge,
                        this.camera,
                        dimId,
                        px,
                        py,
                        pz,
                        pYaw,
                        this.width,
                        this.height,
                        window.getWidth(),
                        window.getHeight()
                );
            }
            this.lastRenderErrorKey = "";
        } catch (Throwable t) {
            String errKey = this.mode2d + ":" + t.getClass().getName() + ":" + t.getMessage();
            if (!errKey.equals(this.lastRenderErrorKey)) {
                this.lastRenderErrorKey = errKey;
                LOGGER.error("RustMap3D render failed (mode2d={})", this.mode2d, t);
            }
        }

        // 2. Render HUD bars and interactive widgets (Mode / Radius / Seed).
        renderHudOverlay(guiGraphics, dimKey, playerInfo);
        super.extractRenderState(guiGraphics);
    }

    private void draw2dPlayerMarker(GuiGraphicsExtractor guiGraphics, double px, double pz, float yawDeg) {
        double bpp = Math.max(1.0e-4, this.lastGuiBlocksPerPixel);
        int sx = (int) Math.round(this.width * 0.5 + (px - this.camera.targetX()) / bpp);
        int sz = (int) Math.round(this.height * 0.5 + (pz - this.camera.targetZ()) / bpp);
        if (sx < -16 || sx > this.width + 16 || sz < -16 || sz > this.height + 16) {
            return;
        }

        // Facing arrow tip (Minecraft yaw=0 faces +Z South, yaw=90 faces -X West).
        double rad = Math.toRadians(yawDeg);
        double dirX = -Math.sin(rad);
        double dirZ = Math.cos(rad);
        int tipX = (int) Math.round(sx + dirX * 9.0);
        int tipZ = (int) Math.round(sz + dirZ * 9.0);

        // Outer dark halo + bright cyan-white core + amber nose indicator.
        guiGraphics.fill(sx - 4, sz - 4, sx + 5, sz + 5, 0xFF0A101C);
        guiGraphics.fill(sx - 3, sz - 3, sx + 4, sz + 4, 0xFF38E8FF);
        guiGraphics.fill(tipX - 2, tipZ - 2, tipX + 3, tipZ + 3, 0xFFFFB830);
    }

    private void renderHudOverlay(GuiGraphicsExtractor guiGraphics, String dimKey, PlayerInfo info) {
        CacheStats stats = this.bridge.cacheStats();
        int pending = this.extractor.pendingCount();

        // Top translucent status bar
        guiGraphics.fill(0, 0, this.width, 28, 0xCC080C14);
        String topLeft = String.format(
                Locale.ROOT,
                "RustMap3D [%s | %s]  XYZ: %d, %d, %d  Chunk: (%d, %d)  Facing: %s",
                this.mode2d ? "2D" : "3D",
                dimKey,
                info.blockX(),
                info.blockY(),
                info.blockZ(),
                info.chunkX(),
                info.chunkZ(),
                info.facingName()
        );
        String topRight;
        if (this.mode2d) {
            topRight = String.format(
                    Locale.ROOT,
                    "Real: %d (+%d q) | Seed: %d (r=%d) | Scale: %.2f b/px",
                    stats.cachedChunks(),
                    pending,
                    stats.speculativeChunks(),
                    this.speculativeRadius,
                    this.lastGuiBlocksPerPixel
            );
        } else {
            topRight = String.format(
                    Locale.ROOT,
                    "VRAM: %d | Real: %d | Seed: %d | Tris: %,d | Zoom: %.0fm",
                    this.map3dRenderer.drawableChunkCount(),
                    stats.cachedChunks(),
                    stats.speculativeChunks(),
                    this.map3dRenderer.totalTriangles(),
                    this.camera.distance()
            );
        }

        guiGraphics.text(this.font, topLeft, 10, 10, 0xFFE6EEF8, true);
        int rightWidth = this.font.width(topRight);
        if (16 + this.font.width(topLeft) + rightWidth < this.width) {
            guiGraphics.text(this.font, topRight, this.width - rightWidth - 10, 10, 0xFF9AC4F8, true);
        }

        // Bottom controls hint bar
        guiGraphics.fill(0, this.height - 22, this.width, this.height, 0xCC080C14);
        Component controls = Component.translatable("screen.rustmap3d.controls");
        int controlsX = Math.max(10, (this.width - this.font.width(controls)) / 2);
        guiGraphics.text(this.font, controls, controlsX, this.height - 15, 0xFFC8D6E8, true);
    }

    private void toggleViewMode() {
        this.mode2d = !this.mode2d;
        if (this.modeButton != null) {
            this.modeButton.setMessage(modeButtonLabel());
        }
        this.onModeChanged.accept(this.mode2d);
    }

    private void cycleSpeculativeRadius() {
        int nextIdx = 0;
        for (int i = 0; i < RADIUS_PRESETS.length; i++) {
            if (RADIUS_PRESETS[i] == this.speculativeRadius) {
                nextIdx = (i + 1) % RADIUS_PRESETS.length;
                break;
            }
        }
        this.speculativeRadius = RADIUS_PRESETS[nextIdx];
        this.bridge.setSpeculativeRadius(this.speculativeRadius);
        if (this.radiusButton != null) {
            this.radiusButton.setMessage(radiusButtonLabel());
        }
        this.onRadiusChanged.accept(this.speculativeRadius);
    }

    private void applySeedFromBox() {
        if (this.seedBox == null) {
            return;
        }
        String raw = this.seedBox.getValue().trim();
        if (raw.isEmpty()) {
            this.activeSeed = OptionalLong.empty();
            this.bridge.setWorldSeed(false, 0L);
        } else {
            long parsed = parseMinecraftSeed(raw);
            this.activeSeed = OptionalLong.of(parsed);
            this.seedBox.setValue(Long.toString(parsed));
            this.bridge.setWorldSeed(true, parsed);
        }
        this.seedBox.setFocused(false);
        this.onSeedChanged.accept(this.activeSeed);
    }

    private static long parseMinecraftSeed(String text) {
        try {
            return Long.parseLong(text);
        } catch (NumberFormatException ignored) {
            return text.hashCode();
        }
    }

    private Component modeButtonLabel() {
        return Component.translatable(
                this.mode2d ? "screen.rustmap3d.mode_2d" : "screen.rustmap3d.mode_3d");
    }

    private Component radiusButtonLabel() {
        return Component.translatable("screen.rustmap3d.radius", this.speculativeRadius);
    }

    private void pollContinuousKeyboardNavigation(double dt) {
        if (dt <= 0.0) {
            return;
        }
        double speed = this.camera.distance() * KEY_PAN_BLOCKS_PER_SEC_FACTOR * dt;

        double fwd = 0.0;
        double right = 0.0;
        if (InputConstants.isKeyDown(InputConstants.KEY_W)
                || InputConstants.isKeyDown(InputConstants.KEY_UP)) {
            fwd += speed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_S)
                || InputConstants.isKeyDown(InputConstants.KEY_DOWN)) {
            fwd -= speed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_D)
                || InputConstants.isKeyDown(InputConstants.KEY_RIGHT)) {
            right += speed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_A)
                || InputConstants.isKeyDown(InputConstants.KEY_LEFT)) {
            right -= speed;
        }
        if (fwd != 0.0 || right != 0.0) {
            if (this.mode2d) {
                // In 2D North-up mode, W always moves North (-Z) and D always moves East (+X).
                this.camera.pan2dScreenDrag(-right / Math.max(1.0e-4, this.lastGuiBlocksPerPixel),
                        fwd / Math.max(1.0e-4, this.lastGuiBlocksPerPixel),
                        Math.max(1.0e-4, this.lastGuiBlocksPerPixel));
            } else {
                this.camera.panHorizontal(fwd, right);
            }
        }

        double zoomDelta = 0.0;
        if (InputConstants.isKeyDown(InputConstants.KEY_E)
                || InputConstants.isKeyDown(InputConstants.KEY_EQUALS)) {
            zoomDelta += KEY_ZOOM_PER_SEC * dt;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_Q)
                || InputConstants.isKeyDown(InputConstants.KEY_MINUS)) {
            zoomDelta -= KEY_ZOOM_PER_SEC * dt;
        }
        if (zoomDelta != 0.0) {
            this.camera.zoom(zoomDelta);
        }
    }

    @Override
    public boolean mouseDragged(MouseButtonEvent event, double dragX, double dragY) {
        if (super.mouseDragged(event, dragX, dragY)) {
            return true;
        }
        if (this.mode2d) {
            if (event.isLeftMouse() || event.isRightMouse() || event.isMiddleMouse()) {
                this.camera.pan2dScreenDrag(dragX, dragY, this.lastGuiBlocksPerPixel);
                return true;
            }
            return false;
        }
        if (event.isLeftMouse()) {
            this.camera.orbit(dragX * ORBIT_SENSITIVITY_DEG_PER_PX, dragY * ORBIT_SENSITIVITY_DEG_PER_PX);
            return true;
        }
        if (event.isRightMouse() || event.isMiddleMouse()) {
            this.camera.panScreenDrag(dragX, dragY, this.height);
            return true;
        }
        return false;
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
    public boolean keyPressed(KeyEvent event) {
        if (this.seedBox != null && this.seedBox.isFocused()) {
            int key = event.key();
            if (key == InputConstants.KEY_RETURN || key == InputConstants.KEY_NUMPADENTER) {
                applySeedFromBox();
                return true;
            }
            if (key == InputConstants.KEY_ESCAPE) {
                this.seedBox.setFocused(false);
                return true;
            }
            return super.keyPressed(event);
        }

        if (this.toggleMapKey != null && this.toggleMapKey.matches(event)) {
            onClose();
            return true;
        }
        int key = event.key();
        if (key == InputConstants.KEY_V) {
            toggleViewMode();
            return true;
        }
        if (key == InputConstants.KEY_R
                || key == InputConstants.KEY_SPACE
                || key == InputConstants.KEY_HOME) {
            if (this.minecraft != null && this.minecraft.player != null) {
                LocalPlayer p = this.minecraft.player;
                this.camera.centerOn(p.getX(), p.getY(), p.getZ());
                if (key == InputConstants.KEY_R) {
                    this.camera.resetOrientation();
                }
            }
            return true;
        }
        return super.keyPressed(event);
    }
}
