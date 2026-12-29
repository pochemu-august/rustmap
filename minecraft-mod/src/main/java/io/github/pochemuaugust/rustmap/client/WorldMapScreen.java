package io.github.pochemuaugust.rustmap.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap.bridge.CacheStats;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.PlayerInfo;
import io.github.pochemuaugust.rustmap.bridge.StructurePin;
import io.github.pochemuaugust.rustmap.client.RustMapClient.DeathPoint;
import io.github.pochemuaugust.rustmap.client.render.Map2dCamera;
import io.github.pochemuaugust.rustmap.client.render.Map2dRenderer;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.function.Consumer;
import java.util.function.IntConsumer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.resources.sounds.SimpleSoundInstance;
import net.minecraft.core.BlockPos;
import net.minecraft.network.chat.Component;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.levelgen.Heightmap;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Fullscreen infinite 2D Seed Map Atlas with unified obsidian dark UI, real Minecraft item icons,
 * fast spatial-culled structure markers, filter &amp; search drawer, and right-click teleport menu.
 */
@Environment(EnvType.CLIENT)
public final class WorldMapScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);
    private static final double KEY_PAN_PIXELS_PER_SEC = 440.0;
    private static final double KEY_ZOOM_PER_SEC = 2.6;
    private static final double COMMON_STRUCTURE_MAX_BPP = 20.0;
    private static final double RARE_STRUCTURE_MAX_BPP = 56.0;
    private static final int RARE_STRUCTURES_MASK =
            StructurePin.bit(StructurePin.OCEAN_MONUMENT)
                    | StructurePin.bit(StructurePin.WOODLAND_MANSION)
                    | StructurePin.bit(StructurePin.ANCIENT_CITY)
                    | StructurePin.bit(StructurePin.NETHER_FORTRESS)
                    | StructurePin.bit(StructurePin.BASTION_REMNANT);
    private static final long STRUCTURE_QUERY_MIN_INTERVAL_NANOS = 120_000_000L;

    // Unified Obsidian Dark Design Tokens (identical across toolbar, drawer, tooltips, and RMB menu)
    private static final int COL_PANEL_BG = 0xEE0B0D12;
    private static final int COL_PANEL_HEADER = 0xF412151D;
    private static final int COL_INPUT_BG = 0xF0080A0E;
    private static final int COL_BORDER = 0xFF232833;
    private static final int COL_BORDER_ACTIVE = 0xFF475266;
    private static final int COL_BTN_BG = 0xE611141B;
    private static final int COL_BTN_HOVER = 0xF21B202A;
    private static final int COL_BTN_ACTIVE = 0xF21E2430;
    private static final int COL_ACCENT = 0xFFD8E0EC;
    private static final int COL_TEXT_PRIMARY = 0xFFECEFF4;
    private static final int COL_TEXT_SECONDARY = 0xFF8892A2;
    private static final int COL_SWITCH_OFF = 0xFF1D222C;
    private static final int COL_SWITCH_ON = 0xFF3E4B61;
    private static final int COL_KNOB_OFF = 0xFF667184;
    private static final int COL_KNOB_ON = 0xFFF1F5F9;
    private static final int COL_SPAWN_ACCENT = 0xFF5EC28B;
    private static final int COL_DEATH_ACCENT = 0xFFD95353;

    // Layout metrics
    private static final int PAD = 10;
    private static final int TOP_Y = 10;
    private static final int TOP_H = 22;
    private static final int DRAWER_X = PAD;
    private static final int DRAWER_Y = TOP_Y + TOP_H + 6;
    private static final int DRAWER_W = 198;
    private static final int ROW_H = 20;
    private static final int CTX_MENU_W = 142;
    private static final int CTX_HEADER_H = 19;
    private static final int CTX_ITEM_H = 20;

    // Cached Minecraft ItemStacks for map & filter icons
    private static final ItemStack[] STRUCTURE_ICONS = {
            new ItemStack(Items.BELL),               // Village
            new ItemStack(Items.CROSSBOW),           // Pillager Outpost
            new ItemStack(Items.CHISELED_SANDSTONE), // Desert Pyramid
            new ItemStack(Items.MOSSY_COBBLESTONE),  // Jungle Temple
            new ItemStack(Items.CAULDRON),           // Swamp Hut
            new ItemStack(Items.PRISMARINE_SHARD),   // Ocean Monument
            new ItemStack(Items.TOTEM_OF_UNDYING),   // Woodland Mansion
            new ItemStack(Items.SCULK_SENSOR),       // Ancient City
            new ItemStack(Items.BLAZE_ROD),          // Nether Fortress
            new ItemStack(Items.GOLD_BLOCK),         // Bastion Remnant
            new ItemStack(Items.ELYTRA)              // End City
    };
    private static final ItemStack ICON_SPAWN = new ItemStack(Items.COMPASS);
    private static final ItemStack ICON_DEATH = new ItemStack(Items.SKELETON_SKULL);

    private final NativeBridge bridge;
    private final Map2dRenderer map2dRenderer;
    private final Map2dCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private final List<DeathPoint> deathPoints;
    private final OptionalLong activeSeed;
    private final Consumer<Boolean> onShowRealChanged;
    private final IntConsumer onStructureMaskChanged;
    private final Consumer<Boolean> onShowSpawnChanged;
    private final Consumer<Boolean> onShowDeathsChanged;
    private final Consumer<Boolean> onShowDetailsChanged;

    private boolean showRealChunks;
    private int structureMask;
    private boolean showSpawn;
    private boolean showDeaths;
    private boolean showDetails;
    private boolean filterDrawerOpen;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";
    private String statusToast = "";
    private long statusToastUntilNanos;

    // Styled search EditBox inside filter drawer
    private EditBox searchBox;

    // Toolbar & info bounds
    private int btnChunksX;
    private int btnChunksW;
    private int btnFilterX;
    private int btnFilterW;
    private int btnInfoX;
    private int btnInfoW;
    private int infoPillX;
    private int infoPillW;
    private int btnFindNearestX;
    private int btnFindNearestY;
    private int btnFindNearestW;
    private int btnAllX;
    private int btnAllY;
    private int btnAllW;
    private int btnNoneX;
    private int btnNoneY;
    private int btnNoneW;

    // Map drag & right-click context menu state
    private boolean mapDragging;
    private boolean rmbPressed;
    private boolean rmbDragged;
    private double rmbDownX;
    private double rmbDownY;
    private boolean ctxMenuOpen;
    private int ctxMenuX;
    private int ctxMenuY;
    private int ctxWorldX;
    private int ctxWorldZ;

    // Padded structure viewport cache with query throttling (zero flicker, zero drag stalls)
    private List<StructurePin> cachedStructures = List.of();
    private int lastStructDim = Integer.MIN_VALUE;
    private int lastStructMask = Integer.MIN_VALUE;
    private int lastStructMinX = Integer.MIN_VALUE;
    private int lastStructMaxX = Integer.MIN_VALUE;
    private int lastStructMinZ = Integer.MIN_VALUE;
    private int lastStructMaxZ = Integer.MIN_VALUE;
    private long lastStructQueryNanos;

    private record HoveredMarker(String title, int x, int z, int accentColor) {
    }

    public WorldMapScreen(
            NativeBridge bridge,
            Map2dRenderer map2dRenderer,
            Map2dCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey,
            boolean initialShowRealChunks,
            int initialStructureMask,
            boolean initialShowSpawn,
            boolean initialShowDeaths,
            boolean initialShowDetails,
            OptionalLong initialSeed,
            List<DeathPoint> deathPoints,
            Consumer<Boolean> onShowRealChanged,
            IntConsumer onStructureMaskChanged,
            Consumer<Boolean> onShowSpawnChanged,
            Consumer<Boolean> onShowDeathsChanged,
            Consumer<Boolean> onShowDetailsChanged
    ) {
        super(Component.translatable("screen.rustmap.title"));
        this.bridge = bridge;
        this.map2dRenderer = map2dRenderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
        this.showRealChunks = initialShowRealChunks;
        this.structureMask = initialStructureMask;
        this.showSpawn = initialShowSpawn;
        this.showDeaths = initialShowDeaths;
        this.showDetails = initialShowDetails;
        this.activeSeed = initialSeed;
        this.deathPoints = deathPoints;
        this.onShowRealChanged = onShowRealChanged;
        this.onStructureMaskChanged = onStructureMaskChanged;
        this.onShowSpawnChanged = onShowSpawnChanged;
        this.onShowDeathsChanged = onShowDeathsChanged;
        this.onShowDetailsChanged = onShowDetailsChanged;
    }

    @Override
    protected void init() {
        super.init();
        this.lastFrameNanos = System.nanoTime();
        this.mapDragging = false;
        this.rmbPressed = false;
        this.rmbDragged = false;
        computeToolbarLayout();

        this.searchBox = new EditBox(
                this.font,
                DRAWER_X + 10,
                DRAWER_Y + 10,
                DRAWER_W - 64,
                14,
                Component.translatable("screen.rustmap.search_hint")
        );
        this.searchBox.setBordered(false);
        this.searchBox.setMaxLength(32);
        this.searchBox.setTextColor(COL_TEXT_PRIMARY);
        this.searchBox.setHint(Component.translatable("screen.rustmap.search_hint"));
        addRenderableWidget(this.searchBox);

        syncEditBoxVisibility();
    }

    private void computeToolbarLayout() {
        int x = PAD;
        this.btnChunksX = x;
        this.btnChunksW = this.font.width(Component.translatable("screen.rustmap.chunks")) + 18;
        x += this.btnChunksW + 6;

        this.btnFilterX = x;
        this.btnFilterW = this.font.width(Component.translatable("screen.rustmap.filters")) + 26;
        x += this.btnFilterW + 6;

        this.btnInfoX = x;
        this.btnInfoW = this.font.width(Component.translatable("screen.rustmap.info")) + 18;

        this.btnFindNearestX = DRAWER_X + DRAWER_W - 48;
        this.btnFindNearestY = DRAWER_Y + 6;
        this.btnFindNearestW = 42;

        int halfW = (DRAWER_W - 18) / 2;
        this.btnAllX = DRAWER_X + 6;
        this.btnAllY = DRAWER_Y + 28;
        this.btnAllW = halfW;
        this.btnNoneX = DRAWER_X + 12 + halfW;
        this.btnNoneY = DRAWER_Y + 28;
        this.btnNoneW = halfW;
    }

    private void syncEditBoxVisibility() {
        if (this.searchBox != null) {
            this.searchBox.setVisible(this.filterDrawerOpen);
            this.searchBox.active = this.filterDrawerOpen;
            if (!this.filterDrawerOpen) {
                this.searchBox.setFocused(false);
            }
        }
    }

    private void playClickSound() {
        if (this.minecraft != null) {
            this.minecraft.getSoundManager().play(
                    SimpleSoundInstance.forUI(SoundEvents.UI_BUTTON_CLICK)
            );
        }
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor guiGraphics) {
        guiGraphics.fillGradient(0, 0, this.width, this.height, 0xF2080A0F, 0xF80D1017);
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

        boolean typing = this.searchBox != null && this.searchBox.isFocused();
        if (!typing) {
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

        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();
        boolean pointerOverUi = isPointerOverUi(mouseX, mouseY, dimId);

        // 2. Render structure, world-spawn, and death-point item icons on the map.
        HoveredMarker hovered = null;
        double currentBpp = this.camera.blocksPerPixel();
        if (this.activeSeed.isPresent()
                && this.structureMask != 0
                && currentBpp <= RARE_STRUCTURE_MAX_BPP) {
            int effectiveMask = currentBpp <= COMMON_STRUCTURE_MAX_BPP
                    ? this.structureMask
                    : (this.structureMask & RARE_STRUCTURES_MASK);
            if (effectiveMask != 0) {
                hovered = renderStructureIcons(guiGraphics, dimId, effectiveMask, now, mouseX, mouseY, pointerOverUi);
            }
        }
        if (this.showSpawn) {
            HoveredMarker sp = renderSpawnMarker(guiGraphics, level, dimKey, mouseX, mouseY, pointerOverUi);
            if (sp != null) {
                hovered = sp;
            }
        }
        if (this.showDeaths && !this.deathPoints.isEmpty()) {
            HoveredMarker dp = renderDeathMarkers(guiGraphics, dimKey, mouseX, mouseY, pointerOverUi);
            if (dp != null) {
                hovered = dp;
            }
        }

        // 3. Render unified Obsidian Dark toolbar, optional filter drawer, and telemetry pill.
        renderTopToolbar(guiGraphics, dimKey, playerInfo, mouseX, mouseY);
        if (this.filterDrawerOpen) {
            renderFilterDrawer(guiGraphics, dimId, mouseX, mouseY);
        }

        super.extractRenderState(guiGraphics);

        // 4. Bottom-left cursor coordinates + biome pill & hover tooltips.
        int cursorBlockX = this.camera.screenToBlockX(mouseX, this.width);
        int cursorBlockZ = this.camera.screenToBlockZ(mouseY, this.height);
        Optional<String> cursorBiome = this.bridge.sampleBiomeName(dimId, cursorBlockX, cursorBlockZ);
        renderBottomCursorPill(guiGraphics, cursorBlockX, cursorBlockZ, cursorBiome);

        if (hovered != null && !this.ctxMenuOpen && !pointerOverUi) {
            renderMarkerTooltip(guiGraphics, hovered, mouseX, mouseY);
        }

        if (!this.statusToast.isEmpty() && now < this.statusToastUntilNanos) {
            int tw = this.font.width(this.statusToast) + 16;
            int tx = (this.width - tw) / 2;
            int ty = this.height - 34;
            drawGlassBox(guiGraphics, tx, ty, tw, 20, COL_PANEL_BG, COL_BORDER_ACTIVE);
            guiGraphics.text(this.font, this.statusToast, tx + 8, ty + 6, COL_TEXT_PRIMARY, true);
        }

        // 5. Right-click context menu on top of everything.
        if (this.ctxMenuOpen) {
            renderContextMenu(guiGraphics, mouseX, mouseY);
        }
    }

    private HoveredMarker renderStructureIcons(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int effectiveMask,
            long nowNanos,
            int mouseX,
            int mouseY,
            boolean pointerOverUi
    ) {
        int viewMinX = this.camera.screenToBlockX(0, this.width);
        int viewMaxX = this.camera.screenToBlockX(this.width, this.width);
        int viewMinZ = this.camera.screenToBlockZ(0, this.height);
        int viewMaxZ = this.camera.screenToBlockZ(this.height, this.height);

        boolean filterChanged = dimId != this.lastStructDim || effectiveMask != this.lastStructMask;
        boolean viewportOutOfCache = viewMinX < this.lastStructMinX
                || viewMaxX > this.lastStructMaxX
                || viewMinZ < this.lastStructMinZ
                || viewMaxZ > this.lastStructMaxZ;

        if (filterChanged
                || (viewportOutOfCache
                        && nowNanos - this.lastStructQueryNanos >= STRUCTURE_QUERY_MIN_INTERVAL_NANOS)) {
            int padX = Math.max(256, Math.min(2048, (int) ((viewMaxX - viewMinX) * 0.25)));
            int padZ = Math.max(256, Math.min(2048, (int) ((viewMaxZ - viewMinZ) * 0.25)));
            this.lastStructDim = dimId;
            this.lastStructMask = effectiveMask;
            this.lastStructMinX = viewMinX - padX;
            this.lastStructMaxX = viewMaxX + padX;
            this.lastStructMinZ = viewMinZ - padZ;
            this.lastStructMaxZ = viewMaxZ + padZ;
            this.lastStructQueryNanos = nowNanos;
            this.cachedStructures = this.bridge.findStructures(
                    dimId,
                    this.lastStructMinX,
                    this.lastStructMaxX,
                    this.lastStructMinZ,
                    this.lastStructMaxZ,
                    effectiveMask,
                    256
            );
        }

        double bpp = this.camera.blocksPerPixel();
        double halfW = this.width * 0.5;
        double halfH = this.height * 0.5;
        HoveredMarker hovered = null;

        for (StructurePin pin : this.cachedStructures) {
            int sx = (int) Math.round(halfW + (pin.blockX() - this.camera.centerX()) / bpp);
            int sy = (int) Math.round(halfH + (pin.blockZ() - this.camera.centerZ()) / bpp);
            if (sx < -16 || sx > this.width + 16 || sy < -16 || sy > this.height + 16) {
                continue;
            }
            int kind = pin.kind();
            int accent = StructurePin.accentColor(kind);
            ItemStack icon = (kind >= 0 && kind < STRUCTURE_ICONS.length)
                    ? STRUCTURE_ICONS[kind]
                    : ICON_SPAWN;
            drawMapIconBadge(guiGraphics, icon, sx, sy, accent);

            if (!pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9) {
                String name = Component.translatable(StructurePin.translationKey(kind)).getString();
                hovered = new HoveredMarker(name, pin.blockX(), pin.blockZ(), accent);
            }
        }
        return hovered;
    }

    private HoveredMarker renderSpawnMarker(
            GuiGraphicsExtractor guiGraphics,
            ClientLevel level,
            String dimKey,
            int mouseX,
            int mouseY,
            boolean pointerOverUi
    ) {
        var respawn = level.getRespawnData();
        if (respawn == null || !respawn.dimension().identifier().toString().equals(dimKey)) {
            return null;
        }
        BlockPos pos = respawn.pos();
        double bpp = this.camera.blocksPerPixel();
        int sx = (int) Math.round(this.width * 0.5 + (pos.getX() - this.camera.centerX()) / bpp);
        int sy = (int) Math.round(this.height * 0.5 + (pos.getZ() - this.camera.centerZ()) / bpp);
        if (sx < -16 || sx > this.width + 16 || sy < -16 || sy > this.height + 16) {
            return null;
        }
        drawMapIconBadge(guiGraphics, ICON_SPAWN, sx, sy, COL_SPAWN_ACCENT);
        if (!pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9) {
            return new HoveredMarker(
                    Component.translatable("screen.rustmap.world_spawn").getString(),
                    pos.getX(),
                    pos.getZ(),
                    COL_SPAWN_ACCENT
            );
        }
        return null;
    }

    private HoveredMarker renderDeathMarkers(
            GuiGraphicsExtractor guiGraphics,
            String dimKey,
            int mouseX,
            int mouseY,
            boolean pointerOverUi
    ) {
        double bpp = this.camera.blocksPerPixel();
        double halfW = this.width * 0.5;
        double halfH = this.height * 0.5;
        HoveredMarker hovered = null;

        for (int i = 0; i < this.deathPoints.size(); i++) {
            DeathPoint dp = this.deathPoints.get(i);
            if (!dp.dimensionKey().equals(dimKey)) {
                continue;
            }
            int sx = (int) Math.round(halfW + (dp.x() - this.camera.centerX()) / bpp);
            int sy = (int) Math.round(halfH + (dp.z() - this.camera.centerZ()) / bpp);
            if (sx < -16 || sx > this.width + 16 || sy < -16 || sy > this.height + 16) {
                continue;
            }
            drawMapIconBadge(guiGraphics, ICON_DEATH, sx, sy, COL_DEATH_ACCENT);
            if (!pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9) {
                String label = Component.translatable("screen.rustmap.death_point").getString();
                if (i > 0) {
                    label = label + " #" + (i + 1);
                }
                hovered = new HoveredMarker(label, dp.x(), dp.z(), COL_DEATH_ACCENT);
            }
        }
        return hovered;
    }

    private static void drawMapIconBadge(
            GuiGraphicsExtractor guiGraphics,
            ItemStack icon,
            int cx,
            int cy,
            int accentBorder
    ) {
        guiGraphics.fill(cx - 8, cy - 8, cx + 9, cy + 9, accentBorder);
        guiGraphics.fill(cx - 7, cy - 7, cx + 8, cy + 8, 0xEE0B0D12);
        drawScaledItem(guiGraphics, icon, cx - 6, cy - 6, 0.75f);
    }

    private static void drawScaledItem(
            GuiGraphicsExtractor guiGraphics,
            ItemStack stack,
            int x,
            int y,
            float scale
    ) {
        guiGraphics.pose().pushMatrix();
        guiGraphics.pose().translate(x, y);
        guiGraphics.pose().scale(scale, scale);
        guiGraphics.item(stack, 0, 0);
        guiGraphics.pose().popMatrix();
    }

    private void renderTopToolbar(
            GuiGraphicsExtractor guiGraphics,
            String dimKey,
            PlayerInfo info,
            int mouseX,
            int mouseY
    ) {
        drawToolbarTab(
                guiGraphics,
                this.btnChunksX,
                TOP_Y,
                this.btnChunksW,
                TOP_H,
                Component.translatable("screen.rustmap.chunks").getString(),
                this.showRealChunks,
                isInside(mouseX, mouseY, this.btnChunksX, TOP_Y, this.btnChunksW, TOP_H)
        );

        drawToolbarTab(
                guiGraphics,
                this.btnFilterX,
                TOP_Y,
                this.btnFilterW,
                TOP_H,
                Component.translatable("screen.rustmap.filters").getString()
                        + (this.filterDrawerOpen ? " ▴" : " ▾"),
                this.filterDrawerOpen,
                isInside(mouseX, mouseY, this.btnFilterX, TOP_Y, this.btnFilterW, TOP_H)
        );

        drawToolbarTab(
                guiGraphics,
                this.btnInfoX,
                TOP_Y,
                this.btnInfoW,
                TOP_H,
                Component.translatable("screen.rustmap.info").getString(),
                this.showDetails,
                isInside(mouseX, mouseY, this.btnInfoX, TOP_Y, this.btnInfoW, TOP_H)
        );

        // Top-right telemetry + read-only world seed (clickable to copy seed) when Info is ON.
        this.infoPillW = 0;
        if (this.showDetails) {
            CacheStats stats = this.bridge.cacheStats();
            int pending = this.extractor.pendingCount();
            String seedPart = this.activeSeed.isPresent()
                    ? ("  •  " + Component.translatable("screen.rustmap.seed_label").getString()
                            + ": " + this.activeSeed.getAsLong())
                    : "";
            String telemetry = String.format(
                    Locale.ROOT,
                    "%s  •  %d, %d, %d  •  %d ch (+%d)  •  %.1f b/px%s",
                    dimKey.replace("minecraft:", ""),
                    info.blockX(),
                    info.blockY(),
                    info.blockZ(),
                    stats.cachedChunks(),
                    pending,
                    this.camera.blocksPerPixel(),
                    seedPart
            );
            int tw = this.font.width(telemetry) + 16;
            int tx = this.width - tw - PAD;
            if (tx > this.btnInfoX + this.btnInfoW + 8) {
                this.infoPillX = tx;
                this.infoPillW = tw;
                boolean infoHover = isInside(mouseX, mouseY, tx, TOP_Y, tw, TOP_H);
                drawGlassBox(
                        guiGraphics,
                        tx,
                        TOP_Y,
                        tw,
                        TOP_H,
                        infoHover ? COL_BTN_HOVER : COL_PANEL_BG,
                        infoHover ? COL_BORDER_ACTIVE : COL_BORDER
                );
                guiGraphics.text(
                        this.font,
                        telemetry,
                        tx + 8,
                        TOP_Y + 7,
                        infoHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                        true
                );
            }
        }
    }

    private void drawToolbarTab(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            String text,
            boolean active,
            boolean hovered
    ) {
        int bg = active ? COL_BTN_ACTIVE : (hovered ? COL_BTN_HOVER : COL_BTN_BG);
        int border = (active || hovered) ? COL_BORDER_ACTIVE : COL_BORDER;
        drawGlassBox(guiGraphics, x, y, w, h, bg, border);
        if (active) {
            // Subtle bottom accent bar instead of green square
            guiGraphics.fill(x + 4, y + h - 2, x + w - 4, y + h - 1, COL_ACCENT);
        }
        int tx = x + (w - this.font.width(text)) / 2;
        guiGraphics.text(
                this.font,
                text,
                tx,
                y + 7,
                active ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                true
        );
    }

    private void renderFilterDrawer(GuiGraphicsExtractor guiGraphics, int dimId, int mouseX, int mouseY) {
        List<Integer> filteredKinds = filteredStructureKinds(dimId);
        int drawerH = computeDrawerHeight(filteredKinds.size());

        drawGlassBox(guiGraphics, DRAWER_X, DRAWER_Y, DRAWER_W, drawerH, COL_PANEL_BG, COL_BORDER);

        // Search input frame + "Find" button
        boolean searchFocused = this.searchBox != null && this.searchBox.isFocused();
        drawGlassBox(
                guiGraphics,
                DRAWER_X + 6,
                DRAWER_Y + 6,
                DRAWER_W - 58,
                18,
                COL_INPUT_BG,
                searchFocused ? COL_BORDER_ACTIVE : COL_BORDER
        );

        boolean findHover = isInside(mouseX, mouseY, this.btnFindNearestX, this.btnFindNearestY, this.btnFindNearestW, 18);
        drawGlassBox(
                guiGraphics,
                this.btnFindNearestX,
                this.btnFindNearestY,
                this.btnFindNearestW,
                18,
                findHover ? COL_BTN_HOVER : COL_BTN_BG,
                findHover ? COL_BORDER_ACTIVE : COL_BORDER
        );
        Component findLabel = Component.translatable("screen.rustmap.find");
        guiGraphics.text(
                this.font,
                findLabel,
                this.btnFindNearestX + (this.btnFindNearestW - this.font.width(findLabel)) / 2,
                this.btnFindNearestY + 5,
                COL_TEXT_PRIMARY,
                true
        );

        // "All" & "None" quick buttons
        boolean allHover = isInside(mouseX, mouseY, this.btnAllX, this.btnAllY, this.btnAllW, 16);
        drawGlassBox(guiGraphics, this.btnAllX, this.btnAllY, this.btnAllW, 16,
                allHover ? COL_BTN_HOVER : COL_BTN_BG, allHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component allLabel = Component.translatable("screen.rustmap.all");
        guiGraphics.text(this.font, allLabel,
                this.btnAllX + (this.btnAllW - this.font.width(allLabel)) / 2,
                this.btnAllY + 4, allHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

        boolean noneHover = isInside(mouseX, mouseY, this.btnNoneX, this.btnNoneY, this.btnNoneW, 16);
        drawGlassBox(guiGraphics, this.btnNoneX, this.btnNoneY, this.btnNoneW, 16,
                noneHover ? COL_BTN_HOVER : COL_BTN_BG, noneHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component noneLabel = Component.translatable("screen.rustmap.none");
        guiGraphics.text(this.font, noneLabel,
                this.btnNoneX + (this.btnNoneW - this.font.width(noneLabel)) / 2,
                this.btnNoneY + 4, noneHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

        // Structure filter rows with real Minecraft item icons & sleek pill toggle switches
        int y = DRAWER_Y + 50;
        for (int kind : filteredKinds) {
            boolean enabled = (this.structureMask & StructurePin.bit(kind)) != 0;
            drawFilterRow(
                    guiGraphics,
                    y,
                    STRUCTURE_ICONS[kind],
                    Component.translatable(StructurePin.translationKey(kind)),
                    enabled,
                    StructurePin.accentColor(kind),
                    mouseX,
                    mouseY
            );
            y += ROW_H;
        }

        // Divider + World Spawn & Death Points toggles
        guiGraphics.fill(DRAWER_X + 8, y + 3, DRAWER_X + DRAWER_W - 8, y + 4, COL_BORDER);
        y += 8;

        drawFilterRow(
                guiGraphics,
                y,
                ICON_SPAWN,
                Component.translatable("screen.rustmap.world_spawn"),
                this.showSpawn,
                COL_SPAWN_ACCENT,
                mouseX,
                mouseY
        );
        y += ROW_H;
        drawFilterRow(
                guiGraphics,
                y,
                ICON_DEATH,
                Component.translatable("screen.rustmap.death_points"),
                this.showDeaths,
                COL_DEATH_ACCENT,
                mouseX,
                mouseY
        );
    }

    private void drawFilterRow(
            GuiGraphicsExtractor guiGraphics,
            int y,
            ItemStack icon,
            Component label,
            boolean enabled,
            int accent,
            int mouseX,
            int mouseY
    ) {
        boolean rowHover = isInside(mouseX, mouseY, DRAWER_X + 4, y, DRAWER_W - 8, ROW_H);
        if (rowHover) {
            guiGraphics.fill(DRAWER_X + 4, y, DRAWER_X + DRAWER_W - 4, y + ROW_H, COL_BTN_HOVER);
        }
        if (enabled) {
            guiGraphics.fill(DRAWER_X + 4, y + 4, DRAWER_X + 6, y + ROW_H - 4, accent);
        }
        drawScaledItem(guiGraphics, icon, DRAWER_X + 10, y + 4, 0.75f);
        guiGraphics.text(
                this.font,
                label,
                DRAWER_X + 27,
                y + 6,
                enabled ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                true
        );
        drawPillSwitch(guiGraphics, DRAWER_X + DRAWER_W - 28, y + 5, enabled);
    }

    /** Draws a sleek 20x10 obsidian pill toggle switch (replaces raw green squares). */
    private static void drawPillSwitch(GuiGraphicsExtractor guiGraphics, int x, int y, boolean on) {
        int track = on ? COL_SWITCH_ON : COL_SWITCH_OFF;
        int border = on ? COL_BORDER_ACTIVE : COL_BORDER;
        drawGlassBox(guiGraphics, x, y, 20, 10, track, border);
        int knobX = on ? (x + 11) : (x + 2);
        int knobColor = on ? COL_KNOB_ON : COL_KNOB_OFF;
        guiGraphics.fill(knobX, y + 2, knobX + 7, y + 8, knobColor);
    }

    private void renderBottomCursorPill(
            GuiGraphicsExtractor guiGraphics,
            int cursorX,
            int cursorZ,
            Optional<String> cursorBiome
    ) {
        String biomeDisplay = cursorBiome.map(WorldMapScreen::formatBiomeName).orElse("No seed");
        String text = String.format(Locale.ROOT, "X %d, Z %d  •  %s", cursorX, cursorZ, biomeDisplay);
        int pillW = this.font.width(text) + 16;
        int py = this.height - 28;
        drawGlassBox(guiGraphics, PAD, py, pillW, 20, COL_PANEL_BG, COL_BORDER);
        guiGraphics.text(this.font, text, PAD + 8, py + 6, COL_TEXT_PRIMARY, true);
    }

    private void renderMarkerTooltip(
            GuiGraphicsExtractor guiGraphics,
            HoveredMarker marker,
            int mouseX,
            int mouseY
    ) {
        String text = String.format(Locale.ROOT, "%s  •  %d, %d", marker.title(), marker.x(), marker.z());
        int tw = this.font.width(text) + 16;
        int tx = Math.min(this.width - tw - 8, mouseX + 12);
        int ty = Math.max(TOP_Y + TOP_H + 6, mouseY - 22);
        drawGlassBox(guiGraphics, tx, ty, tw, 18, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(tx + 1, ty + 1, tx + 3, ty + 17, marker.accentColor());
        guiGraphics.text(this.font, text, tx + 8, ty + 5, COL_TEXT_PRIMARY, true);
    }

    private void renderContextMenu(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 6;
        int x = this.ctxMenuX;
        int y = this.ctxMenuY;

        // Uses exact same Obsidian Dark tokens as the rest of the UI
        drawGlassBox(guiGraphics, x, y, CTX_MENU_W, menuH, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(x + 1, y + 1, x + CTX_MENU_W - 1, y + CTX_HEADER_H, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + CTX_HEADER_H, x + CTX_MENU_W - 1, y + CTX_HEADER_H + 1, COL_BORDER);
        String header = String.format(Locale.ROOT, "X %d, Z %d", this.ctxWorldX, this.ctxWorldZ);
        guiGraphics.text(this.font, header, x + 8, y + 6, COL_TEXT_SECONDARY, true);

        Component[] labels = {
                Component.translatable("screen.rustmap.ctx_teleport"),
                Component.translatable("screen.rustmap.ctx_copy"),
                Component.translatable("screen.rustmap.ctx_center")
        };

        for (int i = 0; i < labels.length; i++) {
            int iy = y + CTX_HEADER_H + 3 + i * CTX_ITEM_H;
            boolean hovered = isInside(mouseX, mouseY, x + 2, iy, CTX_MENU_W - 4, CTX_ITEM_H);
            if (hovered) {
                guiGraphics.fill(x + 2, iy, x + CTX_MENU_W - 2, iy + CTX_ITEM_H, COL_BTN_HOVER);
            }
            guiGraphics.text(
                    this.font,
                    labels[i],
                    x + 8,
                    iy + 6,
                    hovered ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                    true
            );
        }
    }

    private static void drawGlassBox(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            int bg,
            int border
    ) {
        guiGraphics.fill(x, y, x + w, y + h, border);
        guiGraphics.fill(x + 1, y + 1, x + w - 1, y + h - 1, bg);
    }

    private static boolean isInside(double mx, double my, int x, int y, int w, int h) {
        return mx >= x && mx < x + w && my >= y && my < y + h;
    }

    private List<Integer> filteredStructureKinds(int dimId) {
        int[] all = StructurePin.kindsForDimension(dimId);
        String query = this.searchBox != null ? this.searchBox.getValue().trim().toLowerCase(Locale.ROOT) : "";
        List<Integer> list = new ArrayList<>(all.length);
        for (int kind : all) {
            if (query.isEmpty()) {
                list.add(kind);
            } else {
                String localized = Component.translatable(StructurePin.translationKey(kind))
                        .getString()
                        .toLowerCase(Locale.ROOT);
                String key = StructurePin.translationKey(kind).toLowerCase(Locale.ROOT);
                if (localized.contains(query) || key.contains(query)) {
                    list.add(kind);
                }
            }
        }
        return list;
    }

    private static int computeDrawerHeight(int structureRowCount) {
        return 50 + structureRowCount * ROW_H + 8 + ROW_H * 2 + 8;
    }

    private boolean isPointerOverUi(double mx, double my, int dimId) {
        if (this.ctxMenuOpen) {
            int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 6;
            if (isInside(mx, my, this.ctxMenuX, this.ctxMenuY, CTX_MENU_W, menuH)) {
                return true;
            }
        }
        int topRightX = this.btnInfoX + this.btnInfoW;
        if (isInside(mx, my, PAD, TOP_Y, topRightX - PAD, TOP_H)) {
            return true;
        }
        if (this.infoPillW > 0 && isInside(mx, my, this.infoPillX, TOP_Y, this.infoPillW, TOP_H)) {
            return true;
        }
        if (this.filterDrawerOpen) {
            int h = computeDrawerHeight(filteredStructureKinds(dimId).size());
            return isInside(mx, my, DRAWER_X, DRAWER_Y, DRAWER_W, h);
        }
        return false;
    }

    private int activeDimensionId() {
        if (this.minecraft == null || this.minecraft.level == null) {
            return 0;
        }
        return LoadedChunkExtractor.resolveDimensionId(
                this.bridge,
                this.minecraft.level.dimension().identifier().toString()
        );
    }

    private void jumpToNearestFilteredStructure() {
        if (this.activeSeed.isEmpty()) {
            showToast(Component.translatable("screen.rustmap.no_seed_toast").getString());
            return;
        }
        int dimId = activeDimensionId();
        List<Integer> matched = filteredStructureKinds(dimId);
        int queryMask = 0;
        for (int kind : matched) {
            queryMask |= StructurePin.bit(kind);
        }
        if (queryMask == 0) {
            showToast(Component.translatable("screen.rustmap.not_found_toast").getString());
            return;
        }

        if ((this.structureMask & queryMask) == 0) {
            this.structureMask |= queryMask;
            this.onStructureMaskChanged.accept(this.structureMask);
        }

        int cx = (int) Math.floor(this.camera.centerX());
        int cz = (int) Math.floor(this.camera.centerZ());
        Optional<StructurePin> found = this.bridge.findNearestStructure(dimId, cx, cz, queryMask, 48_000);
        if (found.isPresent()) {
            StructurePin pin = found.get();
            this.camera.centerOn(pin.blockX(), pin.blockZ());
            if (this.camera.blocksPerPixel() > 8.0) {
                this.camera.resetZoom();
            }
            String name = Component.translatable(StructurePin.translationKey(pin.kind())).getString();
            showToast(name + " (" + pin.blockX() + ", " + pin.blockZ() + ")");
            if (this.searchBox != null) {
                this.searchBox.setFocused(false);
            }
        } else {
            showToast(Component.translatable("screen.rustmap.not_found_toast").getString());
        }
    }

    private void showToast(String message) {
        this.statusToast = message;
        this.statusToastUntilNanos = System.nanoTime() + 3_000_000_000L;
    }

    private boolean handleContextMenuClick(double mouseX, double mouseY) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 6;
        if (!isInside(mouseX, mouseY, this.ctxMenuX, this.ctxMenuY, CTX_MENU_W, menuH)) {
            this.ctxMenuOpen = false;
            return false;
        }
        int relY = (int) mouseY - (this.ctxMenuY + CTX_HEADER_H + 3);
        int idx = relY >= 0 ? relY / CTX_ITEM_H : -1;
        this.ctxMenuOpen = false;

        if (idx >= 0 && idx <= 2) {
            playClickSound();
        }
        if (idx == 0) {
            teleportTo(this.ctxWorldX, this.ctxWorldZ);
        } else if (idx == 1) {
            if (this.minecraft != null) {
                this.minecraft.keyboardHandler.setClipboard(this.ctxWorldX + " " + this.ctxWorldZ);
                showToast(Component.translatable("screen.rustmap.copied_toast",
                        this.ctxWorldX + " " + this.ctxWorldZ).getString());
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

    private boolean handleToolbarAndDrawerClick(double mx, double my) {
        if (isInside(mx, my, this.btnChunksX, TOP_Y, this.btnChunksW, TOP_H)) {
            playClickSound();
            this.showRealChunks = !this.showRealChunks;
            this.onShowRealChanged.accept(this.showRealChunks);
            return true;
        }
        if (isInside(mx, my, this.btnFilterX, TOP_Y, this.btnFilterW, TOP_H)) {
            playClickSound();
            this.filterDrawerOpen = !this.filterDrawerOpen;
            syncEditBoxVisibility();
            return true;
        }
        if (isInside(mx, my, this.btnInfoX, TOP_Y, this.btnInfoW, TOP_H)) {
            playClickSound();
            this.showDetails = !this.showDetails;
            this.onShowDetailsChanged.accept(this.showDetails);
            return true;
        }
        if (this.infoPillW > 0
                && this.activeSeed.isPresent()
                && isInside(mx, my, this.infoPillX, TOP_Y, this.infoPillW, TOP_H)) {
            playClickSound();
            if (this.minecraft != null) {
                String seedStr = Long.toString(this.activeSeed.getAsLong());
                this.minecraft.keyboardHandler.setClipboard(seedStr);
                showToast(Component.translatable("screen.rustmap.seed_copied_toast", seedStr).getString());
            }
            return true;
        }

        if (this.filterDrawerOpen) {
            int dimId = activeDimensionId();
            List<Integer> filteredKinds = filteredStructureKinds(dimId);
            int drawerH = computeDrawerHeight(filteredKinds.size());
            if (!isInside(mx, my, DRAWER_X, DRAWER_Y, DRAWER_W, drawerH)) {
                return false;
            }
            if (isInside(mx, my, this.btnFindNearestX, this.btnFindNearestY, this.btnFindNearestW, 18)) {
                playClickSound();
                jumpToNearestFilteredStructure();
                return true;
            }
            if (isInside(mx, my, this.btnAllX, this.btnAllY, this.btnAllW, 16)) {
                playClickSound();
                for (int kind : filteredKinds) {
                    this.structureMask |= StructurePin.bit(kind);
                }
                this.onStructureMaskChanged.accept(this.structureMask);
                return true;
            }
            if (isInside(mx, my, this.btnNoneX, this.btnNoneY, this.btnNoneW, 16)) {
                playClickSound();
                for (int kind : filteredKinds) {
                    this.structureMask &= ~StructurePin.bit(kind);
                }
                this.onStructureMaskChanged.accept(this.structureMask);
                return true;
            }
            int y = DRAWER_Y + 50;
            for (int kind : filteredKinds) {
                if (isInside(mx, my, DRAWER_X + 4, y, DRAWER_W - 8, ROW_H)) {
                    playClickSound();
                    this.structureMask ^= StructurePin.bit(kind);
                    this.onStructureMaskChanged.accept(this.structureMask);
                    return true;
                }
                y += ROW_H;
            }
            y += 8;
            if (isInside(mx, my, DRAWER_X + 4, y, DRAWER_W - 8, ROW_H)) {
                playClickSound();
                this.showSpawn = !this.showSpawn;
                this.onShowSpawnChanged.accept(this.showSpawn);
                return true;
            }
            y += ROW_H;
            if (isInside(mx, my, DRAWER_X + 4, y, DRAWER_W - 8, ROW_H)) {
                playClickSound();
                this.showDeaths = !this.showDeaths;
                this.onShowDeathsChanged.accept(this.showDeaths);
                return true;
            }
            return false;
        }
        return false;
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
        if (event.isLeftMouse()) {
            if (handleToolbarAndDrawerClick(event.x(), event.y())) {
                return true;
            }
            if (super.mouseClicked(event, isDoubleClick)) {
                return true;
            }
            if (this.searchBox != null) {
                this.searchBox.setFocused(false);
            }
            this.mapDragging = true;
            return true;
        }
        if (event.isRightMouse()) {
            this.rmbPressed = true;
            this.rmbDragged = false;
            this.rmbDownX = event.x();
            this.rmbDownY = event.y();
            return true;
        }
        if (event.isMiddleMouse()) {
            this.mapDragging = true;
            return true;
        }
        return super.mouseClicked(event, isDoubleClick);
    }

    @Override
    public boolean mouseReleased(MouseButtonEvent event) {
        if (event.isLeftMouse() || event.isMiddleMouse()) {
            this.mapDragging = false;
        }
        if (event.isRightMouse() && this.rmbPressed) {
            this.rmbPressed = false;
            if (!this.rmbDragged && !isPointerOverUi(event.x(), event.y(), activeDimensionId())) {
                playClickSound();
                int menuH = CTX_HEADER_H + CTX_ITEM_H * 3 + 6;
                this.ctxWorldX = this.camera.screenToBlockX(event.x(), this.width);
                this.ctxWorldZ = this.camera.screenToBlockZ(event.y(), this.height);
                this.ctxMenuX = Math.max(6, Math.min(this.width - CTX_MENU_W - 6, (int) event.x()));
                this.ctxMenuY = Math.max(TOP_Y + TOP_H + 4, Math.min(this.height - menuH - 6, (int) event.y()));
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
        if ((event.isLeftMouse() || event.isMiddleMouse()) && this.mapDragging) {
            this.ctxMenuOpen = false;
            this.camera.panScreenDrag(dragX, dragY);
            return true;
        }
        if (event.isRightMouse() && this.rmbPressed) {
            if (isPointerOverUi(event.x(), event.y(), activeDimensionId())) {
                return false;
            }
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
        int key = event.key();
        if (this.searchBox != null && this.searchBox.isFocused()) {
            if (key == InputConstants.KEY_RETURN || key == InputConstants.KEY_NUMPADENTER) {
                playClickSound();
                jumpToNearestFilteredStructure();
                return true;
            }
            if (key == InputConstants.KEY_ESCAPE) {
                this.searchBox.setFocused(false);
                return true;
            }
            return super.keyPressed(event);
        }

        if (this.ctxMenuOpen && key == InputConstants.KEY_ESCAPE) {
            this.ctxMenuOpen = false;
            return true;
        }
        if (this.filterDrawerOpen && key == InputConstants.KEY_ESCAPE) {
            this.filterDrawerOpen = false;
            syncEditBoxVisibility();
            return true;
        }

        if (this.toggleMapKey != null && this.toggleMapKey.matches(event)) {
            onClose();
            return true;
        }
        if (key == InputConstants.KEY_C) {
            playClickSound();
            this.showRealChunks = !this.showRealChunks;
            this.onShowRealChanged.accept(this.showRealChunks);
            return true;
        }
        if (key == InputConstants.KEY_F) {
            playClickSound();
            this.filterDrawerOpen = !this.filterDrawerOpen;
            syncEditBoxVisibility();
            return true;
        }
        if (key == InputConstants.KEY_I) {
            playClickSound();
            this.showDetails = !this.showDetails;
            this.onShowDetailsChanged.accept(this.showDetails);
            return true;
        }
        if (key == InputConstants.KEY_R
                || key == InputConstants.KEY_SPACE
                || key == InputConstants.KEY_HOME) {
            if (this.minecraft != null && this.minecraft.player != null) {
                playClickSound();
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
