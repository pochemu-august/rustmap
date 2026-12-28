package io.github.pochemuaugust.rustmap.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap.bridge.CacheStats;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap.bridge.StructurePin;
import io.github.pochemuaugust.rustmap.client.render.Map2dCamera;
import io.github.pochemuaugust.rustmap.client.render.Map2dRenderer;
import java.util.List;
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
import net.minecraft.world.level.levelgen.Heightmap;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Fullscreen infinite 2D Seed Map Atlas ({@code ±30,000,000}) with explored-chunk overlay,
 * vanilla structure markers, minimal toggleable HUD, and right-click teleport context menu.
 */
@Environment(EnvType.CLIENT)
public final class WorldMapScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);
    private static final double KEY_PAN_PIXELS_PER_SEC = 440.0;
    private static final double KEY_ZOOM_PER_SEC = 2.6;
    private static final double MAX_STRUCTURE_BPP = 36.0;
    private static final int CTX_MENU_W = 132;
    private static final int CTX_ITEM_H = 18;
    private static final int CTX_HEADER_H = 16;

    private final NativeBridge bridge;
    private final Map2dRenderer map2dRenderer;
    private final Map2dCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private final Consumer<Boolean> onShowRealChanged;
    private final Consumer<Boolean> onShowStructuresChanged;
    private final Consumer<Boolean> onShowDetailsChanged;
    private final Consumer<OptionalLong> onSeedChanged;

    private boolean showRealChunks;
    private boolean showStructures;
    private boolean showDetails;
    private OptionalLong activeSeed;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";

    private Button realChunksButton;
    private Button structuresButton;
    private Button detailsButton;
    private EditBox seedBox;
    private Button applySeedButton;

    // Right-click context menu state
    private boolean rmbPressed;
    private boolean rmbDragged;
    private double rmbDownX;
    private double rmbDownY;
    private boolean ctxMenuOpen;
    private int ctxMenuX;
    private int ctxMenuY;
    private int ctxWorldX;
    private int ctxWorldZ;

    // Cached structure pins for current viewport
    private List<StructurePin> cachedStructures = List.of();
    private int lastStructDim = Integer.MIN_VALUE;
    private int lastStructMinX = Integer.MIN_VALUE;
    private int lastStructMaxX = Integer.MIN_VALUE;
    private int lastStructMinZ = Integer.MIN_VALUE;
    private int lastStructMaxZ = Integer.MIN_VALUE;

    public WorldMapScreen(
            NativeBridge bridge,
            Map2dRenderer map2dRenderer,
            Map2dCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey,
            boolean initialShowRealChunks,
            boolean initialShowStructures,
            boolean initialShowDetails,
            OptionalLong initialSeed,
            Consumer<Boolean> onShowRealChanged,
            Consumer<Boolean> onShowStructuresChanged,
            Consumer<Boolean> onShowDetailsChanged,
            Consumer<OptionalLong> onSeedChanged
    ) {
        super(Component.translatable("screen.rustmap.title"));
        this.bridge = bridge;
        this.map2dRenderer = map2dRenderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
        this.showRealChunks = initialShowRealChunks;
        this.showStructures = initialShowStructures;
        this.showDetails = initialShowDetails;
        this.activeSeed = initialSeed;
        this.onShowRealChanged = onShowRealChanged;
        this.onShowStructuresChanged = onShowStructuresChanged;
        this.onShowDetailsChanged = onShowDetailsChanged;
        this.onSeedChanged = onSeedChanged;
    }

    @Override
    protected void init() {
        super.init();
        this.lastFrameNanos = System.nanoTime();

        int y = 8;
        int x = 8;

        this.realChunksButton = addRenderableWidget(
                Button.builder(realChunksButtonLabel(), btn -> toggleRealChunks())
                        .bounds(x, y, 86, 18)
                        .build()
        );
        x += 90;

        this.structuresButton = addRenderableWidget(
                Button.builder(structuresButtonLabel(), btn -> toggleStructures())
                        .bounds(x, y, 96, 18)
                        .build()
        );
        x += 100;

        this.detailsButton = addRenderableWidget(
                Button.builder(detailsButtonLabel(), btn -> toggleDetails())
                        .bounds(x, y, 76, 18)
                        .build()
        );
        x += 80;

        this.seedBox = new EditBox(
                this.font,
                x,
                y + 1,
                140,
                16,
                Component.translatable("screen.rustmap.seed_hint")
        );
        this.seedBox.setMaxLength(32);
        this.seedBox.setHint(Component.translatable("screen.rustmap.seed_hint"));
        if (this.activeSeed.isPresent()) {
            this.seedBox.setValue(Long.toString(this.activeSeed.getAsLong()));
        }
        addRenderableWidget(this.seedBox);
        x += 144;

        this.applySeedButton = addRenderableWidget(
                Button.builder(Component.translatable("screen.rustmap.apply_seed"), btn -> applySeedFromBox())
                        .bounds(x, y, 42, 18)
                        .build()
        );

        updateSeedWidgetsVisibility();
    }

    private void updateSeedWidgetsVisibility() {
        if (this.seedBox != null) {
            this.seedBox.setVisible(this.showDetails);
            this.seedBox.active = this.showDetails;
            if (!this.showDetails) {
                this.seedBox.setFocused(false);
            }
        }
        if (this.applySeedButton != null) {
            this.applySeedButton.setVisible(this.showDetails);
            this.applySeedButton.active = this.showDetails;
        }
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

        // 1. Render 2D map + explored chunks + vector player arrow.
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

        // 2. Render structure pins (if enabled and zoomed close enough).
        StructurePin hoveredStructure = null;
        if (this.showStructures && this.activeSeed.isPresent()
                && this.camera.blocksPerPixel() <= MAX_STRUCTURE_BPP) {
            hoveredStructure = renderStructurePins(guiGraphics, dimId);
        }

        // 3. Render minimal HUD (plus optional detailed stats when toggled on).
        int cursorBlockX = this.camera.screenToBlockX(guiGraphics.mouseX(), this.width);
        int cursorBlockZ = this.camera.screenToBlockZ(guiGraphics.mouseY(), this.height);
        Optional<String> cursorBiome = this.bridge.sampleBiomeName(dimId, cursorBlockX, cursorBlockZ);
        renderHudOverlay(guiGraphics, dimKey, playerInfo, cursorBlockX, cursorBlockZ, cursorBiome, hoveredStructure);

        // 4. Render top toolbar widgets.
        super.extractRenderState(guiGraphics);

        // 5. Render right-click context menu on top of everything.
        if (this.ctxMenuOpen) {
            renderContextMenu(guiGraphics);
        }
    }

    private StructurePin renderStructurePins(GuiGraphicsExtractor guiGraphics, int dimId) {
        int minX = this.camera.screenToBlockX(0, this.width) - 128;
        int maxX = this.camera.screenToBlockX(this.width, this.width) + 128;
        int minZ = this.camera.screenToBlockZ(0, this.height) - 128;
        int maxZ = this.camera.screenToBlockZ(this.height, this.height) + 128;

        // Re-query only when viewport shifted by at least 256 blocks or dimension changed.
        if (dimId != this.lastStructDim
                || minX < this.lastStructMinX
                || maxX > this.lastStructMaxX
                || minZ < this.lastStructMinZ
                || maxZ > this.lastStructMaxZ) {
            int pad = 512;
            this.lastStructDim = dimId;
            this.lastStructMinX = minX - pad;
            this.lastStructMaxX = maxX + pad;
            this.lastStructMinZ = minZ - pad;
            this.lastStructMaxZ = maxZ + pad;
            this.cachedStructures = this.bridge.findStructures(
                    dimId,
                    this.lastStructMinX,
                    this.lastStructMaxX,
                    this.lastStructMinZ,
                    this.lastStructMaxZ,
                    256
            );
        }

        double bpp = this.camera.blocksPerPixel();
        double halfW = this.width * 0.5;
        double halfH = this.height * 0.5;
        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();
        StructurePin hovered = null;

        for (StructurePin pin : this.cachedStructures) {
            int sx = (int) Math.round(halfW + (pin.blockX() - this.camera.centerX()) / bpp);
            int sy = (int) Math.round(halfH + (pin.blockZ() - this.camera.centerZ()) / bpp);
            if (sx < -12 || sx > this.width + 12 || sy < 28 || sy > this.height + 12) {
                continue;
            }
            // Crisp dark-bordered square badge with letter code
            guiGraphics.fill(sx - 6, sy - 6, sx + 7, sy + 7, 0xEE0A0E16);
            guiGraphics.fill(sx - 5, sy - 5, sx + 6, sy + 6, pin.argbColor());
            String code = pin.shortCode();
            int cw = this.font.width(code);
            guiGraphics.text(this.font, code, sx - cw / 2 + 1, sy - 3, 0xFF0A0E16, false);

            if (Math.abs(mouseX - sx) <= 7 && Math.abs(mouseY - sy) <= 7) {
                hovered = pin;
            }
        }
        return hovered;
    }

    private void renderHudOverlay(
            GuiGraphicsExtractor guiGraphics,
            String dimKey,
            PlayerInfo info,
            int cursorX,
            int cursorZ,
            Optional<String> cursorBiome,
            StructurePin hoveredStructure
    ) {
        // Optional detailed status bar at top-right (only when Info is ON)
        if (this.showDetails) {
            CacheStats stats = this.bridge.cacheStats();
            int pending = this.extractor.pendingCount();
            String details = String.format(
                    Locale.ROOT,
                    "%s | XYZ: %d, %d, %d | Chunks: %d (+%d) | Tiles: %d | %.2f b/px",
                    dimKey.replace("minecraft:", ""),
                    info.blockX(),
                    info.blockY(),
                    info.blockZ(),
                    stats.cachedChunks(),
                    pending,
                    stats.cachedTiles(),
                    this.camera.blocksPerPixel()
            );
            int dw = this.font.width(details) + 12;
            int dx = Math.max(8, this.width - dw - 8);
            guiGraphics.fill(dx, 8, dx + dw, 26, 0xCC0A101C);
            guiGraphics.text(this.font, details, dx + 6, 13, 0xFFD8E6F8, true);
        }

        // Compact bottom-left cursor pill (X, Z + biome name)
        String biomeDisplay = cursorBiome.map(WorldMapScreen::formatBiomeName).orElse("No seed");
        String cursorText = String.format(Locale.ROOT, "X %d, Z %d  •  %s", cursorX, cursorZ, biomeDisplay);
        int pillW = this.font.width(cursorText) + 14;
        guiGraphics.fill(8, this.height - 26, 8 + pillW, this.height - 8, 0xCC0A101C);
        guiGraphics.text(this.font, cursorText, 15, this.height - 21, 0xFFF2F6FC, true);

        // Hovered structure tooltip near mouse pointer
        if (hoveredStructure != null && !this.ctxMenuOpen) {
            String tip = String.format(
                    Locale.ROOT,
                    "%s (%d, %d)",
                    hoveredStructure.displayName(),
                    hoveredStructure.blockX(),
                    hoveredStructure.blockZ()
            );
            int tw = this.font.width(tip) + 10;
            int tx = Math.min(this.width - tw - 6, guiGraphics.mouseX() + 12);
            int ty = Math.max(30, guiGraphics.mouseY() - 18);
            guiGraphics.fill(tx, ty, tx + tw, ty + 16, 0xE60A101C);
            guiGraphics.text(this.font, tip, tx + 5, ty + 4, 0xFFFFE699, true);
        }
    }

    private void renderContextMenu(GuiGraphicsExtractor guiGraphics) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 4;
        int x = this.ctxMenuX;
        int y = this.ctxMenuY;
        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();

        // Outer border + dark translucent panel
        guiGraphics.fill(x - 1, y - 1, x + CTX_MENU_W + 1, y + menuH + 1, 0xFF3A4A68);
        guiGraphics.fill(x, y, x + CTX_MENU_W, y + menuH, 0xEC0B111E);

        // Header with coordinates
        String header = String.format(Locale.ROOT, "X %d, Z %d", this.ctxWorldX, this.ctxWorldZ);
        guiGraphics.fill(x, y, x + CTX_MENU_W, y + CTX_HEADER_H, 0xFF141E30);
        guiGraphics.text(this.font, header, x + 6, y + 4, 0xFF9AC4F8, true);

        Component[] labels = {
                Component.translatable("screen.rustmap.ctx_teleport"),
                Component.translatable("screen.rustmap.ctx_copy"),
                Component.translatable("screen.rustmap.ctx_center")
        };

        for (int i = 0; i < labels.length; i++) {
            int iy = y + CTX_HEADER_H + 2 + i * CTX_ITEM_H;
            boolean hovered = mouseX >= x && mouseX < x + CTX_MENU_W
                    && mouseY >= iy && mouseY < iy + CTX_ITEM_H;
            if (hovered) {
                guiGraphics.fill(x + 2, iy, x + CTX_MENU_W - 2, iy + CTX_ITEM_H, 0xFF243B60);
            }
            guiGraphics.text(this.font, labels[i], x + 8, iy + 5, hovered ? 0xFFFFFFFF : 0xFFDCE6F4, true);
        }
    }

    private boolean handleContextMenuClick(double mouseX, double mouseY) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 4;
        if (mouseX < this.ctxMenuX || mouseX >= this.ctxMenuX + CTX_MENU_W
                || mouseY < this.ctxMenuY || mouseY >= this.ctxMenuY + menuH) {
            this.ctxMenuOpen = false;
            return false;
        }
        int relY = (int) mouseY - (this.ctxMenuY + CTX_HEADER_H + 2);
        int idx = relY >= 0 ? relY / CTX_ITEM_H : -1;
        this.ctxMenuOpen = false;

        if (idx == 0) {
            teleportTo(this.ctxWorldX, this.ctxWorldZ);
        } else if (idx == 1) {
            if (this.minecraft != null) {
                this.minecraft.keyboardHandler.setClipboard(this.ctxWorldX + " " + this.ctxWorldZ);
            }
        } else if (idx == 2) {
            this.camera.centerOn(this.ctxWorldX, this.ctxWorldZ);
        }
        return true;
    }

    private void teleportTo(int blockX, int blockZ) {
        Minecraft mc = this.minecraft;
        if (mc == null || mc.player == null || mc.level == null) {
            return;
        }
        String dimKey = mc.level.dimension().identifier().toString();
        int targetY;
        if (dimKey.contains("nether")) {
            targetY = 72;
        } else if (mc.level.hasChunk(blockX >> 4, blockZ >> 4)) {
            int surfaceY = mc.level.getHeight(Heightmap.Types.MOTION_BLOCKING, blockX, blockZ);
            targetY = surfaceY > mc.level.getMinY() ? surfaceY + 1 : 120;
        } else {
            targetY = 140;
        }
        mc.player.connection.sendCommand("tp @s " + blockX + " " + targetY + " " + blockZ);
        onClose();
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

    private void toggleStructures() {
        this.showStructures = !this.showStructures;
        if (this.structuresButton != null) {
            this.structuresButton.setMessage(structuresButtonLabel());
        }
        this.onShowStructuresChanged.accept(this.showStructures);
    }

    private void toggleDetails() {
        this.showDetails = !this.showDetails;
        if (this.detailsButton != null) {
            this.detailsButton.setMessage(detailsButtonLabel());
        }
        updateSeedWidgetsVisibility();
        this.onShowDetailsChanged.accept(this.showDetails);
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
        this.lastStructDim = Integer.MIN_VALUE;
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
                this.showRealChunks ? "screen.rustmap.real_on" : "screen.rustmap.real_off");
    }

    private Component structuresButtonLabel() {
        return Component.translatable(
                this.showStructures ? "screen.rustmap.structures_on" : "screen.rustmap.structures_off");
    }

    private Component detailsButtonLabel() {
        return Component.translatable(
                this.showDetails ? "screen.rustmap.info_on" : "screen.rustmap.info_off");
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
            this.ctxMenuOpen = false;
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
            this.ctxMenuOpen = false;
            this.camera.zoom(zoomDelta);
        }
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent event, boolean isDoubleClick) {
        if (this.ctxMenuOpen) {
            if (event.isLeftMouse()) {
                if (handleContextMenuClick(event.x(), event.y())) {
                    return true;
                }
            } else if (!event.isRightMouse()) {
                this.ctxMenuOpen = false;
            }
        }
        if (event.isRightMouse()) {
            this.rmbPressed = true;
            this.rmbDragged = false;
            this.rmbDownX = event.x();
            this.rmbDownY = event.y();
            return true;
        }
        return super.mouseClicked(event, isDoubleClick);
    }

    @Override
    public boolean mouseReleased(MouseButtonEvent event) {
        if (event.isRightMouse() && this.rmbPressed) {
            this.rmbPressed = false;
            if (!this.rmbDragged) {
                int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 4;
                this.ctxWorldX = this.camera.screenToBlockX(event.x(), this.width);
                this.ctxWorldZ = this.camera.screenToBlockZ(event.y(), this.height);
                this.ctxMenuX = Math.max(6, Math.min(this.width - CTX_MENU_W - 6, (int) event.x()));
                this.ctxMenuY = Math.max(30, Math.min(this.height - menuH - 6, (int) event.y()));
                this.ctxMenuOpen = true;
                return true;
            }
        }
        return super.mouseReleased(event);
    }

    @Override
    public boolean mouseDragged(MouseButtonEvent event, double dragX, double dragY) {
        if (super.mouseDragged(event, dragX, dragY)) {
            return true;
        }
        if (event.isRightMouse() && this.rmbPressed) {
            if (Math.hypot(event.x() - this.rmbDownX, event.y() - this.rmbDownY) > 4.0) {
                this.rmbDragged = true;
            }
        }
        if (event.isLeftMouse() || event.isRightMouse() || event.isMiddleMouse()) {
            this.ctxMenuOpen = false;
            this.camera.panScreenDrag(dragX, dragY);
            return true;
        }
        return false;
    }

    @Override
    public boolean mouseScrolled(double mouseX, double mouseY, double scrollX, double scrollY) {
        if (scrollY != 0.0) {
            this.ctxMenuOpen = false;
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

        if (this.ctxMenuOpen && event.key() == InputConstants.KEY_ESCAPE) {
            this.ctxMenuOpen = false;
            return true;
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
        if (key == InputConstants.KEY_F) {
            toggleStructures();
            return true;
        }
        if (key == InputConstants.KEY_I) {
            toggleDetails();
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
