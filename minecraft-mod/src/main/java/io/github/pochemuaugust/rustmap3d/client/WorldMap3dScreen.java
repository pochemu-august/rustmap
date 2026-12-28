package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap3d.bridge.CacheStats;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap3d.client.render.Map2dCamera;
import io.github.pochemuaugust.rustmap3d.client.render.Map2dRenderer;
import java.util.Locale;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.function.Consumer;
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
 * Fullscreen infinite 2D Seed Map Atlas ({@code ±30,000,000}) with explored-chunk overlay.
 *
 * <ul>
 *   <li><b>Drag / WASD / Arrows:</b> Pan anywhere up to {@code ±30,000,000} blocks.</li>
 *   <li><b>Scroll / Q / E / + / -:</b> Zoom from individual blocks out to continental view.</li>
 *   <li><b>Real Chunks button (or {@code C}):</b> Toggle explored chunk overlay over seed biomes.</li>
 *   <li><b>Seed input + Apply:</b> Auto-filled in singleplayer; editable on multiplayer servers.</li>
 *   <li><b>R / Space / Home:</b> Center on player ({@code R} also resets zoom).</li>
 * </ul>
 */
@Environment(EnvType.CLIENT)
public final class WorldMap3dScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMap3dClient.MOD_ID);
    private static final double KEY_PAN_PIXELS_PER_SEC = 420.0;
    private static final double KEY_ZOOM_PER_SEC = 2.6;

    private final NativeBridge bridge;
    private final Map2dRenderer map2dRenderer;
    private final Map2dCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private final Consumer<Boolean> onShowRealChanged;
    private final Consumer<OptionalLong> onSeedChanged;

    private boolean showRealChunks;
    private OptionalLong activeSeed;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";

    private Button realChunksButton;
    private EditBox seedBox;

    public WorldMap3dScreen(
            NativeBridge bridge,
            Map2dRenderer map2dRenderer,
            Map2dCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey,
            boolean initialShowRealChunks,
            OptionalLong initialSeed,
            Consumer<Boolean> onShowRealChanged,
            Consumer<OptionalLong> onSeedChanged
    ) {
        super(Component.translatable("screen.rustmap3d.title"));
        this.bridge = bridge;
        this.map2dRenderer = map2dRenderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
        this.showRealChunks = initialShowRealChunks;
        this.activeSeed = initialSeed;
        this.onShowRealChanged = onShowRealChanged;
        this.onSeedChanged = onSeedChanged;
    }

    @Override
    protected void init() {
        super.init();
        this.lastFrameNanos = System.nanoTime();

        int y = 32;
        int x = 10;

        this.realChunksButton = addRenderableWidget(
                Button.builder(realChunksButtonLabel(), btn -> toggleRealChunks())
                        .bounds(x, y, 114, 20)
                        .build()
        );
        x += 118;

        this.seedBox = new EditBox(
                this.font,
                x,
                y + 1,
                156,
                18,
                Component.translatable("screen.rustmap3d.seed_hint")
        );
        this.seedBox.setMaxLength(32);
        this.seedBox.setHint(Component.translatable("screen.rustmap3d.seed_hint"));
        if (this.activeSeed.isPresent()) {
            this.seedBox.setValue(Long.toString(this.activeSeed.getAsLong()));
        }
        addRenderableWidget(this.seedBox);
        x += 160;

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

        // 1. Render infinite 2D biome atlas + explored chunk overlay + rotated vector player arrow.
        try {
            this.map2dRenderer.render2d(
                    guiGraphics,
                    this.bridge,
                    this.camera,
                    dimId,
                    this.showRealChunks,
                    px,
                    pz,
                    pYaw,
                    this.width,
                    this.height
            );
            this.lastRenderErrorKey = "";
        } catch (Throwable t) {
            String errKey = t.getClass().getName() + ":" + t.getMessage();
            if (!errKey.equals(this.lastRenderErrorKey)) {
                this.lastRenderErrorKey = errKey;
                LOGGER.error("RustMap 2D atlas render failed", t);
            }
        }

        // 2. Render HUD bars (including cursor world coordinates + vanilla biome under mouse) & widgets.
        int cursorBlockX = this.camera.screenToBlockX(guiGraphics.mouseX(), this.width);
        int cursorBlockZ = this.camera.screenToBlockZ(guiGraphics.mouseY(), this.height);
        Optional<String> cursorBiome = this.bridge.sampleBiomeName(dimId, cursorBlockX, cursorBlockZ);

        renderHudOverlay(guiGraphics, dimKey, playerInfo, cursorBlockX, cursorBlockZ, cursorBiome);
        super.extractRenderState(guiGraphics);
    }

    private void renderHudOverlay(
            GuiGraphicsExtractor guiGraphics,
            String dimKey,
            PlayerInfo info,
            int cursorX,
            int cursorZ,
            Optional<String> cursorBiome
    ) {
        CacheStats stats = this.bridge.cacheStats();
        int pending = this.extractor.pendingCount();

        // Top translucent status bar
        guiGraphics.fill(0, 0, this.width, 28, 0xCC080C14);
        String topLeft = String.format(
                Locale.ROOT,
                "RustMap Atlas [%s]  Player: %d, %d, %d  Facing: %s",
                dimKey,
                info.blockX(),
                info.blockY(),
                info.blockZ(),
                info.facingName()
        );
        String topRight = String.format(
                Locale.ROOT,
                "Explored: %d (+%d q) | Tiles: %d | Scale: %.2f b/px",
                stats.cachedChunks(),
                pending,
                stats.cachedTiles(),
                this.camera.blocksPerPixel()
        );

        guiGraphics.text(this.font, topLeft, 10, 10, 0xFFE6EEF8, true);
        int rightWidth = this.font.width(topRight);
        if (16 + this.font.width(topLeft) + rightWidth < this.width) {
            guiGraphics.text(this.font, topRight, this.width - rightWidth - 10, 10, 0xFF9AC4F8, true);
        }

        // Cursor coordinates + biome pill at bottom-left above controls bar
        String biomeDisplay = cursorBiome.map(WorldMap3dScreen::formatBiomeName).orElse("No seed");
        String cursorText = String.format(
                Locale.ROOT,
                "Cursor: X %d, Z %d  |  Biome: %s",
                cursorX,
                cursorZ,
                biomeDisplay
        );
        int cursorBoxW = this.font.width(cursorText) + 14;
        guiGraphics.fill(8, this.height - 44, 8 + cursorBoxW, this.height - 26, 0xD80A101C);
        guiGraphics.text(this.font, cursorText, 15, this.height - 39, 0xFFF2F6FC, true);

        // Bottom controls hint bar
        guiGraphics.fill(0, this.height - 22, this.width, this.height, 0xCC080C14);
        Component controls = Component.translatable("screen.rustmap3d.controls");
        int controlsX = Math.max(10, (this.width - this.font.width(controls)) / 2);
        guiGraphics.text(this.font, controls, controlsX, this.height - 15, 0xFFC8D6E8, true);
    }

    private static String formatBiomeName(String raw) {
        if (raw.isEmpty()) {
            return "Unknown";
        }
        StringBuilder sb = new StringBuilder(raw.length());
        boolean capNext = true;
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c == '_') {
                sb.append(' ');
                capNext = true;
            } else if (capNext) {
                sb.append(Character.toUpperCase(c));
                capNext = false;
            } else {
                sb.append(c);
            }
        }
        return sb.toString();
    }

    private void toggleRealChunks() {
        this.showRealChunks = !this.showRealChunks;
        if (this.realChunksButton != null) {
            this.realChunksButton.setMessage(realChunksButtonLabel());
        }
        this.onShowRealChanged.accept(this.showRealChunks);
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

    private Component realChunksButtonLabel() {
        return Component.translatable(
                this.showRealChunks ? "screen.rustmap3d.real_on" : "screen.rustmap3d.real_off");
    }

    private void pollContinuousKeyboardNavigation(double dt) {
        if (dt <= 0.0) {
            return;
        }
        double blockSpeed = KEY_PAN_PIXELS_PER_SEC * this.camera.blocksPerPixel() * dt;
        double dx = 0.0;
        double dz = 0.0;
        if (InputConstants.isKeyDown(InputConstants.KEY_W)
                || InputConstants.isKeyDown(InputConstants.KEY_UP)) {
            dz -= blockSpeed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_S)
                || InputConstants.isKeyDown(InputConstants.KEY_DOWN)) {
            dz += blockSpeed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_D)
                || InputConstants.isKeyDown(InputConstants.KEY_RIGHT)) {
            dx += blockSpeed;
        }
        if (InputConstants.isKeyDown(InputConstants.KEY_A)
                || InputConstants.isKeyDown(InputConstants.KEY_LEFT)) {
            dx -= blockSpeed;
        }
        if (dx != 0.0 || dz != 0.0) {
            this.camera.panBlocks(dx, dz);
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
        if (event.isLeftMouse() || event.isRightMouse() || event.isMiddleMouse()) {
            this.camera.panScreenDrag(dragX, dragY);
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
        if (key == InputConstants.KEY_C) {
            toggleRealChunks();
            return true;
        }
        if (key == InputConstants.KEY_R
                || key == InputConstants.KEY_SPACE
                || key == InputConstants.KEY_HOME) {
            if (this.minecraft != null && this.minecraft.player != null) {
                LocalPlayer p = this.minecraft.player;
                this.camera.centerOn(p.getX(), p.getZ());
                if (key == InputConstants.KEY_R) {
                    this.camera.resetZoom();
                }
            }
            return true;
        }
        return super.keyPressed(event);
    }
}
