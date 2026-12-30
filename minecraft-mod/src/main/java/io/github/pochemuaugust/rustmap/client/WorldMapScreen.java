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
import net.minecraft.util.FormattedCharSequence;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.levelgen.Heightmap;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Fullscreen infinite 2D Seed Map Atlas with Obsidian Dark UI, 3-tab side drawer (Structures,
 * Biomes, Waypoints), Xaero-style chunk grid &amp; slime chunk overlays, custom waypoint dialog,
 * and right-click teleport menu.
 */
@Environment(EnvType.CLIENT)
public final class WorldMapScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);
    private static final double KEY_PAN_PIXELS_PER_SEC = 440.0;
    private static final double KEY_ZOOM_PER_SEC = 2.6;
    private static final double ULTRA_DENSE_MAX_BPP = 3.5;
    private static final double DENSE_STRUCTURE_MAX_BPP = 8.0;
    private static final double COMMON_STRUCTURE_MAX_BPP = 20.0;
    private static final double RARE_STRUCTURE_MAX_BPP = 56.0;
    private static final int ULTRA_DENSE_MASK =
            StructurePin.bit(StructurePin.MINESHAFT)
                    | StructurePin.bit(StructurePin.AMETHYST_GEODE)
                    | StructurePin.bit(StructurePin.BURIED_TREASURE)
                    | StructurePin.bit(StructurePin.DESERT_WELL)
                    | StructurePin.bit(StructurePin.NETHER_FOSSIL)
                    | StructurePin.bit(StructurePin.END_GATEWAY);
    private static final int DENSE_STRUCTURES_MASK =
            ULTRA_DENSE_MASK
                    | StructurePin.bit(StructurePin.SHIPWRECK)
                    | StructurePin.bit(StructurePin.OCEAN_RUINS)
                    | StructurePin.bit(StructurePin.RUINED_PORTAL)
                    | StructurePin.bit(StructurePin.TRIAL_CHAMBERS)
                    | StructurePin.bit(StructurePin.IGLOO);
    private static final int RARE_STRUCTURES_MASK =
            StructurePin.bit(StructurePin.OCEAN_MONUMENT)
                    | StructurePin.bit(StructurePin.WOODLAND_MANSION)
                    | StructurePin.bit(StructurePin.ANCIENT_CITY)
                    | StructurePin.bit(StructurePin.STRONGHOLD)
                    | StructurePin.bit(StructurePin.NETHER_FORTRESS)
                    | StructurePin.bit(StructurePin.BASTION_REMNANT)
                    | StructurePin.bit(StructurePin.END_CITY_SHIP);
    private static final long STRUCTURE_QUERY_MIN_INTERVAL_NANOS = 75_000_000L;

    // Unified Obsidian Dark Design Tokens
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
    private static final int COL_GRID_ACCENT = 0xFF94A3B8;
    private static final int COL_SLIME_ACCENT = 0xFF4ADE80;
    private static final int COL_WARN_ACCENT = 0xFFE8B43C;

    // Layout metrics
    private static final int PAD = 10;
    private static final int TOP_Y = 10;
    private static final int TOP_H = 22;
    private static final int DRAWER_X = PAD;
    private static final int DRAWER_Y = TOP_Y + TOP_H + 6;
    private static final int DRAWER_W = 210;
    private static final int TAB_H = 20;
    private static final int ROW_H = 20;
    private static final int CTX_MENU_W = 182;
    private static final int CTX_HEADER_H = 19;
    private static final int CTX_ITEM_H = 20;
    private static final int CTX_ITEM_COUNT = 5;
    private static final int WP_DIALOG_W = 236;
    private static final int WP_DIALOG_H = 148;
    private static final int WARN_W = 310;
    private static final int WARN_H = 128;

    private static final int TAB_STRUCTURES = 0;
    private static final int TAB_BIOMES = 1;
    private static final int TAB_WAYPOINTS = 2;

    // Cached Minecraft ItemStacks for all 26 structure & feature kinds + map overlays
    private static final ItemStack[] STRUCTURE_ICONS = {
            new ItemStack(Items.BELL),               // 0: Village
            new ItemStack(Items.CROSSBOW),           // 1: Pillager Outpost
            new ItemStack(Items.CHISELED_SANDSTONE), // 2: Desert Pyramid
            new ItemStack(Items.MOSSY_COBBLESTONE),  // 3: Jungle Temple
            new ItemStack(Items.CAULDRON),           // 4: Swamp Hut
            new ItemStack(Items.PRISMARINE_SHARD),   // 5: Ocean Monument
            new ItemStack(Items.TOTEM_OF_UNDYING),   // 6: Woodland Mansion
            new ItemStack(Items.SCULK_SENSOR),       // 7: Ancient City
            new ItemStack(Items.BLAZE_ROD),          // 8: Nether Fortress
            new ItemStack(Items.GOLD_BLOCK),         // 9: Bastion Remnant
            new ItemStack(Items.PURPUR_BLOCK),       // 10: End City
            new ItemStack(Items.ENDER_EYE),          // 11: Stronghold
            new ItemStack(Items.TRIAL_KEY),          // 12: Trial Chambers
            new ItemStack(Items.OAK_BOAT),           // 13: Shipwreck
            new ItemStack(Items.OBSIDIAN),           // 14: Ruined Portal
            new ItemStack(Items.SNOWBALL),           // 15: Igloo
            new ItemStack(Items.HEART_OF_THE_SEA),   // 16: Buried Treasure
            new ItemStack(Items.RAIL),               // 17: Mineshaft
            new ItemStack(Items.SEA_LANTERN),        // 18: Ocean Ruins
            new ItemStack(Items.BRUSH),              // 19: Trail Ruins
            new ItemStack(Items.CAMPFIRE),           // 20: Abandoned Camp (MC 26.4.1)
            new ItemStack(Items.AMETHYST_CLUSTER),   // 21: Amethyst Geode
            new ItemStack(Items.SANDSTONE),          // 22: Desert Well
            new ItemStack(Items.BONE_BLOCK),         // 23: Nether Fossil
            new ItemStack(Items.ELYTRA),             // 24: End City (with Ship / Elytra)
            new ItemStack(Items.ENDER_PEARL)         // 25: End Gateway
    };
    private static final ItemStack ICON_SPAWN = new ItemStack(Items.COMPASS);
    private static final ItemStack ICON_DEATH = new ItemStack(Items.SKELETON_SKULL);
    private static final ItemStack ICON_GRID = new ItemStack(Items.IRON_BARS);
    private static final ItemStack ICON_SLIME = new ItemStack(Items.SLIME_BALL);

    private final NativeBridge bridge;
    private final Map2dRenderer map2dRenderer;
    private final Map2dCamera camera;
    private final LoadedChunkExtractor extractor;
    private final KeyMapping toggleMapKey;
    private final RustMapConfig config;
    private final List<DeathPoint> deathPoints;
    private final List<Waypoint> waypoints;
    private final OptionalLong activeSeed;
    private final Runnable onWaypointsChanged;
    private final Consumer<DeathPoint> onDeleteDeath;

    private boolean drawerOpen;
    private boolean structWarnOpen;
    private int activeTab = TAB_STRUCTURES;
    private int drawerScroll;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";
    private String statusToast = "";
    private long statusToastUntilNanos;

    // Temporary pin shown after Biome Finder locates a biome
    private String foundBiomeName;
    private int foundBiomeX;
    private int foundBiomeZ;
    private int foundBiomeColor;
    private int foundBiomeDim = Integer.MIN_VALUE;

    // Styled EditBoxes
    private EditBox searchBox;
    private EditBox wpNameBox;

    // Waypoint creation modal state
    private boolean wpDialogOpen;
    private int wpDialogX;
    private int wpDialogZ;
    private int wpDialogColorIdx;
    private int wpDialogIconIdx;

    // Toolbar bounds
    private int btnChunksX;
    private int btnChunksW;
    private int btnFilterX;
    private int btnFilterW;
    private int btnInfoX;
    private int btnInfoW;
    private int btnSettingsX;
    private int btnSettingsW;
    private int infoPillX;
    private int infoPillW;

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
    private int ctxWorldY = StructurePin.SURFACE_Y_NONE;
    private int ctxWorldZ;

    // Padded non-blocking structure viewport cache + per-quart cursor/spawn caches
    private List<StructurePin> cachedStructures = List.of();
    private int lastStructDim = Integer.MIN_VALUE;
    private int lastStructMask = Integer.MIN_VALUE;
    private int lastStructMinX = Integer.MIN_VALUE;
    private int lastStructMaxX = Integer.MIN_VALUE;
    private int lastStructMinZ = Integer.MIN_VALUE;
    private int lastStructMaxZ = Integer.MIN_VALUE;
    private long lastStructQueryNanos;
    private boolean hadPendingStructures;

    private int cachedCursorDim = Integer.MIN_VALUE;
    private int cachedCursorQx = Integer.MIN_VALUE;
    private int cachedCursorQz = Integer.MIN_VALUE;
    private Optional<String> cachedCursorBiome = Optional.empty();

    private boolean spawnEstQueried;
    private Optional<int[]> cachedSpawnEst = Optional.empty();

    private PlayerInfo cachedPlayerInfo;
    private int lastPlayerDim = Integer.MIN_VALUE;
    private double lastPlayerX = Double.NaN;
    private double lastPlayerY = Double.NaN;
    private double lastPlayerZ = Double.NaN;
    private float lastPlayerYaw = Float.NaN;
    private float lastPlayerPitch = Float.NaN;

    private record HoveredMarker(String title, int x, int y, boolean hasY, int z, int accentColor) {
        static HoveredMarker surface(String title, int x, int z, int accentColor) {
            return new HoveredMarker(title, x, 0, false, z, accentColor);
        }
    }

    public WorldMapScreen(
            NativeBridge bridge,
            Map2dRenderer map2dRenderer,
            Map2dCamera camera,
            LoadedChunkExtractor extractor,
            KeyMapping toggleMapKey,
            RustMapConfig config,
            OptionalLong initialSeed,
            List<DeathPoint> deathPoints,
            List<Waypoint> waypoints,
            Runnable onWaypointsChanged,
            Consumer<DeathPoint> onDeleteDeath
    ) {
        super(Component.translatable("screen.rustmap.title"));
        this.bridge = bridge;
        this.map2dRenderer = map2dRenderer;
        this.camera = camera;
        this.extractor = extractor;
        this.toggleMapKey = toggleMapKey;
        this.config = config;
        this.activeSeed = initialSeed;
        this.deathPoints = deathPoints;
        this.waypoints = waypoints;
        this.onWaypointsChanged = onWaypointsChanged;
        this.onDeleteDeath = onDeleteDeath;
    }

    private void syncFromConfig() {
        this.lastStructMask = Integer.MIN_VALUE;
        syncEditBoxVisibility();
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
                DRAWER_Y + TAB_H + 10,
                DRAWER_W - 66,
                14,
                Component.translatable("screen.rustmap.search_hint")
        );
        this.searchBox.setBordered(false);
        this.searchBox.setMaxLength(32);
        this.searchBox.setTextColor(COL_TEXT_PRIMARY);
        this.searchBox.setHint(Component.translatable("screen.rustmap.search_hint"));
        this.searchBox.setResponder(v -> this.drawerScroll = 0);
        addRenderableWidget(this.searchBox);

        int dlgX = (this.width - WP_DIALOG_W) / 2;
        int dlgY = (this.height - WP_DIALOG_H) / 2;
        this.wpNameBox = new EditBox(
                this.font,
                dlgX + 14,
                dlgY + 32,
                WP_DIALOG_W - 28,
                14,
                Component.translatable("screen.rustmap.wp_name_hint")
        );
        this.wpNameBox.setBordered(false);
        this.wpNameBox.setMaxLength(28);
        this.wpNameBox.setTextColor(COL_TEXT_PRIMARY);
        this.wpNameBox.setHint(Component.translatable("screen.rustmap.wp_name_hint"));
        addRenderableWidget(this.wpNameBox);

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
        x += this.btnInfoW + 6;

        this.btnSettingsX = x;
        this.btnSettingsW = this.font.width(Component.translatable("screen.rustmap.settings")) + 18;
    }

    private void syncEditBoxVisibility() {
        boolean showSearch = this.drawerOpen && !this.wpDialogOpen && !this.structWarnOpen
                && ((this.activeTab == TAB_STRUCTURES && this.config.enableStructurePrediction)
                        || this.activeTab == TAB_BIOMES);
        if (this.searchBox != null) {
            this.searchBox.setVisible(showSearch);
            this.searchBox.active = showSearch;
            this.searchBox.setWidth(this.activeTab == TAB_STRUCTURES ? (DRAWER_W - 66) : (DRAWER_W - 20));
            if (!showSearch) {
                this.searchBox.setFocused(false);
            }
        }
        if (this.wpNameBox != null) {
            this.wpNameBox.setVisible(this.wpDialogOpen);
            this.wpNameBox.active = this.wpDialogOpen;
            if (this.wpDialogOpen) {
                int dlgX = (this.width - WP_DIALOG_W) / 2;
                int dlgY = (this.height - WP_DIALOG_H) / 2;
                this.wpNameBox.setPosition(dlgX + 14, dlgY + 32);
                this.wpNameBox.setFocused(true);
            } else {
                this.wpNameBox.setFocused(false);
            }
        }
    }

    private void playClickSound() {
        if (this.config.enableUiSounds && this.minecraft != null) {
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

        boolean typing = this.wpDialogOpen || this.structWarnOpen
                || (this.searchBox != null && this.searchBox.isFocused());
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
        PlayerInfo playerInfo;
        if (this.cachedPlayerInfo != null
                && dimId == this.lastPlayerDim
                && Double.compare(px, this.lastPlayerX) == 0
                && Double.compare(py, this.lastPlayerY) == 0
                && Double.compare(pz, this.lastPlayerZ) == 0
                && Float.compare(pYaw, this.lastPlayerYaw) == 0
                && Float.compare(pPitch, this.lastPlayerPitch) == 0) {
            playerInfo = this.cachedPlayerInfo;
        } else {
            playerInfo = this.bridge.updatePlayer(px, py, pz, pYaw, pPitch, dimId);
            this.cachedPlayerInfo = playerInfo;
            this.lastPlayerDim = dimId;
            this.lastPlayerX = px;
            this.lastPlayerY = py;
            this.lastPlayerZ = pz;
            this.lastPlayerYaw = pYaw;
            this.lastPlayerPitch = pPitch;
        }

        int overlayFlags = 0;
        if (this.config.showRealChunks) {
            overlayFlags |= NativeBridge.OVERLAY_REAL_CHUNKS;
        }
        if (this.config.showChunkGrid) {
            overlayFlags |= NativeBridge.OVERLAY_CHUNK_GRID;
        }
        if (this.config.showSlimeChunks) {
            overlayFlags |= NativeBridge.OVERLAY_SLIME_CHUNKS;
        }

        // 1. Render 2D map + explored chunks + chunk grid + slime chunks + vector player arrow.
        CacheStats frameStats = null;
        try {
            frameStats = this.map2dRenderer.render2d(
                    guiGraphics,
                    this.bridge,
                    this.camera,
                    dimId,
                    overlayFlags,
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
        if (frameStats == null) {
            frameStats = this.bridge.cacheStats();
        }

        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();
        boolean pointerOverUi = this.wpDialogOpen || this.structWarnOpen || isPointerOverUi(mouseX, mouseY);

        // 2. Render structure, biome-pin, spawn, death, and custom waypoint icons.
        HoveredMarker hovered = null;
        double currentBpp = this.camera.blocksPerPixel();
        if (this.config.enableStructurePrediction
                && this.activeSeed.isPresent()
                && this.config.structureMask != 0
                && currentBpp <= RARE_STRUCTURE_MAX_BPP) {
            int effectiveMask;
            if (currentBpp <= ULTRA_DENSE_MAX_BPP) {
                effectiveMask = this.config.structureMask;
            } else if (currentBpp <= DENSE_STRUCTURE_MAX_BPP) {
                effectiveMask = this.config.structureMask & ~ULTRA_DENSE_MASK;
            } else if (currentBpp <= COMMON_STRUCTURE_MAX_BPP) {
                effectiveMask = this.config.structureMask & ~DENSE_STRUCTURES_MASK;
            } else {
                effectiveMask = this.config.structureMask & RARE_STRUCTURES_MASK;
            }
            if (effectiveMask != 0) {
                hovered = renderStructureIcons(
                        guiGraphics, dimId, effectiveMask, frameStats, now, mouseX, mouseY, pointerOverUi);
            }
        }
        if (this.foundBiomeName != null && this.foundBiomeDim == dimId) {
            HoveredMarker bp = renderFoundBiomePin(guiGraphics, mouseX, mouseY, pointerOverUi);
            if (bp != null) {
                hovered = bp;
            }
        }
        if (this.config.showSpawn) {
            HoveredMarker sp = renderSpawnMarker(guiGraphics, level, dimKey, mouseX, mouseY, pointerOverUi);
            if (sp != null) {
                hovered = sp;
            }
        }
        if (this.config.showDeaths && !this.deathPoints.isEmpty()) {
            HoveredMarker dp = renderDeathMarkers(guiGraphics, dimKey, mouseX, mouseY, pointerOverUi);
            if (dp != null) {
                hovered = dp;
            }
        }
        HoveredMarker wpHover = renderWaypointMarkers(guiGraphics, dimKey, mouseX, mouseY, pointerOverUi);
        if (wpHover != null) {
            hovered = wpHover;
        }

        // 3. Render unified Obsidian Dark toolbar & 3-tab drawer.
        renderTopToolbar(guiGraphics, dimKey, playerInfo, frameStats, mouseX, mouseY);
        if (this.drawerOpen) {
            renderSideDrawer(guiGraphics, dimId, dimKey, mouseX, mouseY);
        }

        // 4. Bottom-left cursor coordinates + quart-cached biome pill & hover tooltips.
        int cursorBlockX = this.camera.screenToBlockX(mouseX, this.width);
        int cursorBlockZ = this.camera.screenToBlockZ(mouseY, this.height);
        int cursorQx = cursorBlockX >> 2;
        int cursorQz = cursorBlockZ >> 2;
        if (dimId != this.cachedCursorDim
                || cursorQx != this.cachedCursorQx
                || cursorQz != this.cachedCursorQz) {
            this.cachedCursorDim = dimId;
            this.cachedCursorQx = cursorQx;
            this.cachedCursorQz = cursorQz;
            this.cachedCursorBiome = this.bridge.sampleBiomeName(dimId, cursorBlockX, cursorBlockZ);
        }
        renderBottomCursorPill(guiGraphics, cursorBlockX, cursorBlockZ, this.cachedCursorBiome);

        if (hovered != null && !this.ctxMenuOpen && !pointerOverUi) {
            renderMarkerTooltip(guiGraphics, hovered, px, pz, mouseX, mouseY);
        }

        if (!this.statusToast.isEmpty() && now < this.statusToastUntilNanos) {
            int tw = this.font.width(this.statusToast) + 16;
            int tx = (this.width - tw) / 2;
            int ty = this.height - 34;
            drawGlassBox(guiGraphics, tx, ty, tw, 20, COL_PANEL_BG, COL_BORDER_ACTIVE);
            guiGraphics.text(this.font, this.statusToast, tx + 8, ty + 6, COL_TEXT_PRIMARY, true);
        }

        // 5. Right-click context menu, Waypoint modal, or Structure prediction warning modal.
        if (this.ctxMenuOpen && !this.wpDialogOpen && !this.structWarnOpen) {
            renderContextMenu(guiGraphics, mouseX, mouseY);
        }
        if (this.wpDialogOpen) {
            renderWaypointDialog(guiGraphics, mouseX, mouseY);
        }
        if (this.structWarnOpen) {
            renderStructWarnModal(guiGraphics, mouseX, mouseY);
        }

        // Render active EditBox (searchBox or wpNameBox) on top of its frame.
        super.extractRenderState(guiGraphics);
    }

    private HoveredMarker renderStructureIcons(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int effectiveMask,
            CacheStats stats,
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
        boolean backgroundActive = stats.pendingStructures() > 0;
        boolean backgroundJustFinished = this.hadPendingStructures && !backgroundActive;
        boolean throttleElapsed =
                nowNanos - this.lastStructQueryNanos >= STRUCTURE_QUERY_MIN_INTERVAL_NANOS;

        if (filterChanged
                || backgroundJustFinished
                || ((viewportOutOfCache || backgroundActive) && throttleElapsed)) {
            if (filterChanged || viewportOutOfCache) {
                int padX = Math.max(512, Math.min(4096, (int) ((viewMaxX - viewMinX) * 0.45)));
                int padZ = Math.max(512, Math.min(4096, (int) ((viewMaxZ - viewMinZ) * 0.45)));
                this.lastStructDim = dimId;
                this.lastStructMask = effectiveMask;
                this.lastStructMinX = viewMinX - padX;
                this.lastStructMaxX = viewMaxX + padX;
                this.lastStructMinZ = viewMinZ - padZ;
                this.lastStructMaxZ = viewMaxZ + padZ;
            }
            this.lastStructQueryNanos = nowNanos;
            // Non-blocking (< 0.05 ms): returns already-cached pins immediately and queues any
            // missing regions on Rust's background rayon structure worker.
            this.cachedStructures = this.bridge.findStructures(
                    dimId,
                    this.lastStructMinX,
                    this.lastStructMaxX,
                    this.lastStructMinZ,
                    this.lastStructMaxZ,
                    effectiveMask,
                    this.config.maxStructurePins
            );
            this.hadPendingStructures = this.bridge.cacheStats().pendingStructures() > 0;
        } else {
            this.hadPendingStructures = backgroundActive;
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
                String name = formatStructureTitle(pin);
                hovered = new HoveredMarker(
                        name, pin.blockX(), pin.startY(), pin.hasStartY(), pin.blockZ(), accent);
            }
        }
        return hovered;
    }

    private static String formatStructureTitle(StructurePin pin) {
        String base = Component.translatable(StructurePin.translationKey(pin.kind())).getString();
        List<String> tags = new ArrayList<>(2);
        if (pin.hasVariant(StructurePin.VARIANT_ABANDONED_VILLAGE)) {
            tags.add(Component.translatable("variant.rustmap.zombie").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_IGLOO_BASEMENT)) {
            tags.add(Component.translatable("variant.rustmap.basement").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_PORTAL_GIANT)) {
            tags.add(Component.translatable("variant.rustmap.giant").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_PORTAL_UNDERGROUND)) {
            tags.add(Component.translatable("variant.rustmap.underground").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_TREASURE_BASTION)) {
            tags.add(Component.translatable("variant.rustmap.treasure").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_MESA_MINESHAFT)) {
            tags.add(Component.translatable("variant.rustmap.mesa").getString());
        }
        if (pin.hasVariant(StructurePin.VARIANT_BEACHED_SHIPWRECK)) {
            tags.add(Component.translatable("variant.rustmap.beached").getString());
        }
        if (tags.isEmpty()) {
            return base;
        }
        return base + " (" + String.join(", ", tags) + ")";
    }

    private HoveredMarker renderFoundBiomePin(
            GuiGraphicsExtractor guiGraphics,
            int mouseX,
            int mouseY,
            boolean pointerOverUi
    ) {
        double bpp = this.camera.blocksPerPixel();
        int sx = (int) Math.round(this.width * 0.5 + (this.foundBiomeX - this.camera.centerX()) / bpp);
        int sy = (int) Math.round(this.height * 0.5 + (this.foundBiomeZ - this.camera.centerZ()) / bpp);
        if (sx < -16 || sx > this.width + 16 || sy < -16 || sy > this.height + 16) {
            return null;
        }
        guiGraphics.fill(sx - 6, sy - 6, sx + 7, sy + 7, 0xFF0B0D12);
        guiGraphics.fill(sx - 5, sy - 5, sx + 6, sy + 6, this.foundBiomeColor);
        guiGraphics.fill(sx - 2, sy - 2, sx + 3, sy + 3, 0xFFFFFFFF);
        if (!pointerOverUi && Math.abs(mouseX - sx) <= 8 && Math.abs(mouseY - sy) <= 8) {
            return HoveredMarker.surface(
                    this.foundBiomeName, this.foundBiomeX, this.foundBiomeZ, this.foundBiomeColor);
        }
        return null;
    }

    private HoveredMarker renderSpawnMarker(
            GuiGraphicsExtractor guiGraphics,
            ClientLevel level,
            String dimKey,
            int mouseX,
            int mouseY,
            boolean pointerOverUi
    ) {
        int spawnX;
        int spawnZ;
        var respawn = level.getRespawnData();
        if (respawn != null && respawn.dimension().identifier().toString().equals(dimKey)) {
            BlockPos pos = respawn.pos();
            spawnX = pos.getX();
            spawnZ = pos.getZ();
        } else if (dimKey.endsWith("overworld")) {
            if (!this.spawnEstQueried) {
                this.spawnEstQueried = true;
                this.cachedSpawnEst = this.bridge.estimateWorldSpawn();
            }
            if (this.cachedSpawnEst.isEmpty()) {
                return null;
            }
            spawnX = this.cachedSpawnEst.get()[0];
            spawnZ = this.cachedSpawnEst.get()[1];
        } else {
            return null;
        }
        double bpp = this.camera.blocksPerPixel();
        int sx = (int) Math.round(this.width * 0.5 + (spawnX - this.camera.centerX()) / bpp);
        int sy = (int) Math.round(this.height * 0.5 + (spawnZ - this.camera.centerZ()) / bpp);
        if (sx < -16 || sx > this.width + 16 || sy < -16 || sy > this.height + 16) {
            return null;
        }
        drawMapIconBadge(guiGraphics, ICON_SPAWN, sx, sy, COL_SPAWN_ACCENT);
        if (!pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9) {
            return HoveredMarker.surface(
                    Component.translatable("screen.rustmap.world_spawn").getString(),
                    spawnX,
                    spawnZ,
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
                hovered = new HoveredMarker(label, dp.x(), dp.y(), true, dp.z(), COL_DEATH_ACCENT);
            }
        }
        return hovered;
    }

    private HoveredMarker renderWaypointMarkers(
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

        for (Waypoint wp : this.waypoints) {
            if (!wp.visible() || !wp.dimensionKey().equals(dimKey)) {
                continue;
            }
            int sx = (int) Math.round(halfW + (wp.x() - this.camera.centerX()) / bpp);
            int sy = (int) Math.round(halfH + (wp.z() - this.camera.centerZ()) / bpp);
            if (sx < -24 || sx > this.width + 24 || sy < -24 || sy > this.height + 24) {
                continue;
            }
            drawMapIconBadge(guiGraphics, wp.iconStack(), sx, sy, wp.color());
            // Compact label pill underneath waypoint badge
            int lw = this.font.width(wp.name()) + 6;
            guiGraphics.fill(sx - lw / 2, sy + 10, sx + lw / 2, sy + 21, 0xCC0B0D12);
            guiGraphics.text(this.font, wp.name(), sx - lw / 2 + 3, sy + 12, COL_TEXT_PRIMARY, false);

            if (!pointerOverUi && Math.abs(mouseX - sx) <= 10 && Math.abs(mouseY - sy) <= 10) {
                hovered = new HoveredMarker(wp.name(), wp.x(), wp.y(), true, wp.z(), wp.color());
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
            CacheStats stats,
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
                this.config.showRealChunks,
                isInside(mouseX, mouseY, this.btnChunksX, TOP_Y, this.btnChunksW, TOP_H)
        );

        drawToolbarTab(
                guiGraphics,
                this.btnFilterX,
                TOP_Y,
                this.btnFilterW,
                TOP_H,
                Component.translatable("screen.rustmap.filters").getString()
                        + (this.drawerOpen ? " ▴" : " ▾"),
                this.drawerOpen,
                isInside(mouseX, mouseY, this.btnFilterX, TOP_Y, this.btnFilterW, TOP_H)
        );

        drawToolbarTab(
                guiGraphics,
                this.btnInfoX,
                TOP_Y,
                this.btnInfoW,
                TOP_H,
                Component.translatable("screen.rustmap.info").getString(),
                this.config.showDetails,
                isInside(mouseX, mouseY, this.btnInfoX, TOP_Y, this.btnInfoW, TOP_H)
        );

        drawToolbarTab(
                guiGraphics,
                this.btnSettingsX,
                TOP_Y,
                this.btnSettingsW,
                TOP_H,
                Component.translatable("screen.rustmap.settings").getString(),
                false,
                isInside(mouseX, mouseY, this.btnSettingsX, TOP_Y, this.btnSettingsW, TOP_H)
        );

        this.infoPillW = 0;
        if (this.config.showDetails) {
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
            if (tx > this.btnSettingsX + this.btnSettingsW + 8) {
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

    private int drawerHeight() {
        return Math.min(340, Math.max(200, this.height - DRAWER_Y - 38));
    }

    private void renderSideDrawer(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            String dimKey,
            int mouseX,
            int mouseY
    ) {
        int drawerH = drawerHeight();
        drawGlassBox(guiGraphics, DRAWER_X, DRAWER_Y, DRAWER_W, drawerH, COL_PANEL_BG, COL_BORDER);

        // 3 Tabs header: Structs | Biomes | Points
        int tabW = DRAWER_W / 3;
        Component[] tabLabels = {
                Component.translatable("screen.rustmap.tab_structures"),
                Component.translatable("screen.rustmap.tab_biomes"),
                Component.translatable("screen.rustmap.tab_waypoints")
        };
        for (int i = 0; i < 3; i++) {
            int tx = DRAWER_X + i * tabW;
            int tw = (i == 2) ? (DRAWER_W - tabW * 2) : tabW;
            boolean active = this.activeTab == i;
            boolean hover = isInside(mouseX, mouseY, tx, DRAWER_Y, tw, TAB_H);
            guiGraphics.fill(
                    tx + 1,
                    DRAWER_Y + 1,
                    tx + tw - (i == 2 ? 1 : 0),
                    DRAWER_Y + TAB_H,
                    active ? COL_BTN_ACTIVE : (hover ? COL_BTN_HOVER : COL_PANEL_HEADER)
            );
            if (active) {
                guiGraphics.fill(tx + 4, DRAWER_Y + TAB_H - 2, tx + tw - 4, DRAWER_Y + TAB_H - 1, COL_ACCENT);
            }
            guiGraphics.text(
                    this.font,
                    tabLabels[i],
                    tx + (tw - this.font.width(tabLabels[i])) / 2,
                    DRAWER_Y + 6,
                    active ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                    true
            );
        }
        guiGraphics.fill(DRAWER_X + 1, DRAWER_Y + TAB_H, DRAWER_X + DRAWER_W - 1, DRAWER_Y + TAB_H + 1, COL_BORDER);

        if (this.activeTab == TAB_STRUCTURES) {
            renderStructuresTab(guiGraphics, dimId, drawerH, mouseX, mouseY);
        } else if (this.activeTab == TAB_BIOMES) {
            renderBiomesTab(guiGraphics, dimId, drawerH, mouseX, mouseY);
        } else {
            renderWaypointsTab(guiGraphics, dimKey, drawerH, mouseX, mouseY);
        }
    }

    private void renderStructuresTab(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        int topY = DRAWER_Y + TAB_H + 6;
        int overlayRows = (dimId == 0) ? 4 : 3;
        int bottomSectionH = overlayRows * ROW_H + 10;
        int listBottom = DRAWER_Y + drawerH - bottomSectionH;

        if (!this.config.enableStructurePrediction) {
            int cardH = Math.min(96, Math.max(66, listBottom - topY - 8));
            drawGlassBox(guiGraphics, DRAWER_X + 6, topY, DRAWER_W - 12, cardH,
                    COL_PANEL_HEADER, COL_BORDER_ACTIVE);
            List<FormattedCharSequence> lines = this.font.split(
                    Component.translatable("screen.rustmap.struct_disabled_hint"),
                    DRAWER_W - 24
            );
            int ty = topY + 8;
            for (FormattedCharSequence line : lines) {
                guiGraphics.text(this.font, line, DRAWER_X + 12, ty, COL_TEXT_SECONDARY, false);
                ty += 10;
            }
            int enableY = topY + cardH - 24;
            boolean enableHover = isInside(mouseX, mouseY, DRAWER_X + 12, enableY, DRAWER_W - 24, 18);
            drawGlassBox(guiGraphics, DRAWER_X + 12, enableY, DRAWER_W - 24, 18,
                    enableHover ? COL_BTN_HOVER : COL_BTN_ACTIVE,
                    enableHover ? COL_WARN_ACCENT : COL_BORDER_ACTIVE);
            Component enableLabel = Component.translatable("screen.rustmap.struct_enable_btn");
            guiGraphics.text(this.font, enableLabel,
                    DRAWER_X + (DRAWER_W - this.font.width(enableLabel)) / 2,
                    enableY + 5, COL_WARN_ACCENT, true);
        } else {
            // Search box frame + Find button
            boolean searchFocused = this.searchBox != null && this.searchBox.isFocused();
            drawGlassBox(guiGraphics, DRAWER_X + 6, topY, DRAWER_W - 58, 18,
                    COL_INPUT_BG, searchFocused ? COL_BORDER_ACTIVE : COL_BORDER);

            int findX = DRAWER_X + DRAWER_W - 48;
            boolean findHover = isInside(mouseX, mouseY, findX, topY, 42, 18);
            drawGlassBox(guiGraphics, findX, topY, 42, 18,
                    findHover ? COL_BTN_HOVER : COL_BTN_BG, findHover ? COL_BORDER_ACTIVE : COL_BORDER);
            Component findLabel = Component.translatable("screen.rustmap.find");
            guiGraphics.text(this.font, findLabel, findX + (42 - this.font.width(findLabel)) / 2,
                    topY + 5, COL_TEXT_PRIMARY, true);

            // All / None buttons
            int btnY = topY + 22;
            int halfW = (DRAWER_W - 18) / 2;
            boolean allHover = isInside(mouseX, mouseY, DRAWER_X + 6, btnY, halfW, 16);
            drawGlassBox(guiGraphics, DRAWER_X + 6, btnY, halfW, 16,
                    allHover ? COL_BTN_HOVER : COL_BTN_BG, allHover ? COL_BORDER_ACTIVE : COL_BORDER);
            Component allLabel = Component.translatable("screen.rustmap.all");
            guiGraphics.text(this.font, allLabel, DRAWER_X + 6 + (halfW - this.font.width(allLabel)) / 2,
                    btnY + 4, allHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

            int noneX = DRAWER_X + 12 + halfW;
            boolean noneHover = isInside(mouseX, mouseY, noneX, btnY, halfW, 16);
            drawGlassBox(guiGraphics, noneX, btnY, halfW, 16,
                    noneHover ? COL_BTN_HOVER : COL_BTN_BG, noneHover ? COL_BORDER_ACTIVE : COL_BORDER);
            Component noneLabel = Component.translatable("screen.rustmap.none");
            guiGraphics.text(this.font, noneLabel, noneX + (halfW - this.font.width(noneLabel)) / 2,
                    btnY + 4, noneHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

            int listTop = btnY + 20;
            int visibleRows = Math.max(1, (listBottom - listTop) / ROW_H);

            List<Integer> kinds = filteredStructureKinds(dimId);
            int maxScroll = Math.max(0, kinds.size() - visibleRows);
            this.drawerScroll = Math.max(0, Math.min(this.drawerScroll, maxScroll));

            int y = listTop;
            for (int i = this.drawerScroll; i < Math.min(kinds.size(), this.drawerScroll + visibleRows); i++) {
                int kind = kinds.get(i);
                boolean enabled = (this.config.structureMask & StructurePin.bit(kind)) != 0;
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
            drawScrollbar(guiGraphics, listTop, listBottom, kinds.size(), visibleRows, this.drawerScroll);
        }

        // Fixed bottom overlays: Spawn, Deaths, Chunk Grid, Slime Chunks (Overworld)
        int ovY = listBottom + 2;
        guiGraphics.fill(DRAWER_X + 8, ovY, DRAWER_X + DRAWER_W - 8, ovY + 1, COL_BORDER);
        ovY += 4;
        drawFilterRow(guiGraphics, ovY, ICON_SPAWN, Component.translatable("screen.rustmap.world_spawn"),
                this.config.showSpawn, COL_SPAWN_ACCENT, mouseX, mouseY);
        ovY += ROW_H;
        drawFilterRow(guiGraphics, ovY, ICON_DEATH, Component.translatable("screen.rustmap.death_points"),
                this.config.showDeaths, COL_DEATH_ACCENT, mouseX, mouseY);
        ovY += ROW_H;
        drawFilterRow(guiGraphics, ovY, ICON_GRID, Component.translatable("screen.rustmap.chunk_grid"),
                this.config.showChunkGrid, COL_GRID_ACCENT, mouseX, mouseY);
        if (dimId == 0) {
            ovY += ROW_H;
            drawFilterRow(guiGraphics, ovY, ICON_SLIME, Component.translatable("screen.rustmap.slime_chunks"),
                    this.config.showSlimeChunks, COL_SLIME_ACCENT, mouseX, mouseY);
        }
    }

    private void renderBiomesTab(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        int topY = DRAWER_Y + TAB_H + 6;
        boolean searchFocused = this.searchBox != null && this.searchBox.isFocused();
        drawGlassBox(guiGraphics, DRAWER_X + 6, topY, DRAWER_W - 12, 18,
                COL_INPUT_BG, searchFocused ? COL_BORDER_ACTIVE : COL_BORDER);

        int listTop = topY + 24;
        int listBottom = DRAWER_Y + drawerH - 6;
        int visibleRows = Math.max(1, (listBottom - listTop) / ROW_H);
        List<BiomeCatalog.Entry> biomes = filteredBiomes(dimId);
        int maxScroll = Math.max(0, biomes.size() - visibleRows);
        this.drawerScroll = Math.max(0, Math.min(this.drawerScroll, maxScroll));

        int y = listTop;
        for (int i = this.drawerScroll; i < Math.min(biomes.size(), this.drawerScroll + visibleRows); i++) {
            BiomeCatalog.Entry entry = biomes.get(i);
            boolean hover = isInside(mouseX, mouseY, DRAWER_X + 4, y, DRAWER_W - 8, ROW_H);
            if (hover) {
                guiGraphics.fill(DRAWER_X + 4, y, DRAWER_X + DRAWER_W - 4, y + ROW_H, COL_BTN_HOVER);
            }
            // Biome color swatch
            guiGraphics.fill(DRAWER_X + 10, y + 5, DRAWER_X + 20, y + 15, COL_BORDER_ACTIVE);
            guiGraphics.fill(DRAWER_X + 11, y + 6, DRAWER_X + 19, y + 14, entry.colorRgb());
            guiGraphics.text(
                    this.font,
                    entry.displayName(),
                    DRAWER_X + 26,
                    y + 6,
                    hover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                    true
            );
            y += ROW_H;
        }
        drawScrollbar(guiGraphics, listTop, listBottom, biomes.size(), visibleRows, this.drawerScroll);
    }

    private void renderWaypointsTab(
            GuiGraphicsExtractor guiGraphics,
            String dimKey,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        List<Waypoint> dimWaypoints = waypointsForDimension(dimKey);
        List<DeathPoint> dimDeaths = deathsForDimension(dimKey);
        int totalRows = dimWaypoints.size() + dimDeaths.size();

        int listTop = DRAWER_Y + TAB_H + 6;
        int addBtnH = 20;
        int listBottom = DRAWER_Y + drawerH - addBtnH - 10;
        int rowH = ROW_H + 2;
        int visibleRows = Math.max(1, (listBottom - listTop) / rowH);
        int maxScroll = Math.max(0, totalRows - visibleRows);
        this.drawerScroll = Math.max(0, Math.min(this.drawerScroll, maxScroll));

        if (totalRows == 0) {
            Component empty = Component.translatable("screen.rustmap.wp_empty");
            guiGraphics.text(this.font, empty, DRAWER_X + 10, listTop + 10, COL_TEXT_SECONDARY, false);
        } else {
            int y = listTop;
            int endIdx = Math.min(totalRows, this.drawerScroll + visibleRows);
            for (int i = this.drawerScroll; i < endIdx; i++) {
                boolean hover = isInside(mouseX, mouseY, DRAWER_X + 4, y, DRAWER_W - 10, rowH);
                if (hover) {
                    guiGraphics.fill(DRAWER_X + 4, y, DRAWER_X + DRAWER_W - 6, y + rowH, COL_BTN_HOVER);
                }
                int delX = DRAWER_X + DRAWER_W - 22;
                int visX = delX - 18;
                int tpX = visX - 22;

                if (i < dimWaypoints.size()) {
                    Waypoint wp = dimWaypoints.get(i);
                    guiGraphics.fill(DRAWER_X + 4, y + 3, DRAWER_X + 6, y + rowH - 3, wp.color());
                    drawScaledItem(guiGraphics, wp.iconStack(), DRAWER_X + 9, y + 5, 0.75f);
                    String label = wp.name();
                    if (this.font.width(label) > 98) {
                        label = this.font.plainSubstrByWidth(label, 92) + "..";
                    }
                    guiGraphics.text(this.font, label, DRAWER_X + 26, y + 7,
                            wp.visible() ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

                    drawMiniAction(guiGraphics, tpX, y + 4, 20, 14, "TP",
                            isInside(mouseX, mouseY, tpX, y + 4, 20, 14), COL_TEXT_PRIMARY);
                    drawMiniAction(guiGraphics, visX, y + 4, 16, 14, wp.visible() ? "●" : "○",
                            isInside(mouseX, mouseY, visX, y + 4, 16, 14),
                            wp.visible() ? wp.color() : COL_TEXT_SECONDARY);
                    drawMiniAction(guiGraphics, delX, y + 4, 14, 14, "×",
                            isInside(mouseX, mouseY, delX, y + 4, 14, 14), COL_DEATH_ACCENT);
                } else {
                    int deathIdx = i - dimWaypoints.size();
                    DeathPoint dp = dimDeaths.get(deathIdx);
                    guiGraphics.fill(DRAWER_X + 4, y + 3, DRAWER_X + 6, y + rowH - 3, COL_DEATH_ACCENT);
                    drawScaledItem(guiGraphics, ICON_DEATH, DRAWER_X + 9, y + 5, 0.75f);
                    String label = Component.translatable("screen.rustmap.death_point").getString()
                            + (deathIdx > 0 ? " #" + (deathIdx + 1) : "")
                            + " (" + dp.x() + ", " + dp.z() + ")";
                    if (this.font.width(label) > 116) {
                        label = this.font.plainSubstrByWidth(label, 110) + "..";
                    }
                    guiGraphics.text(this.font, label, DRAWER_X + 26, y + 7, COL_TEXT_SECONDARY, true);

                    int dTpX = delX - 24;
                    drawMiniAction(guiGraphics, dTpX, y + 4, 20, 14, "TP",
                            isInside(mouseX, mouseY, dTpX, y + 4, 20, 14), COL_TEXT_PRIMARY);
                    drawMiniAction(guiGraphics, delX, y + 4, 14, 14, "×",
                            isInside(mouseX, mouseY, delX, y + 4, 14, 14), COL_DEATH_ACCENT);
                }
                y += rowH;
            }
            drawScrollbar(guiGraphics, listTop, listBottom, totalRows, visibleRows, this.drawerScroll);
        }

        // "+ New Waypoint" button at bottom
        int addY = DRAWER_Y + drawerH - addBtnH - 6;
        boolean addHover = isInside(mouseX, mouseY, DRAWER_X + 6, addY, DRAWER_W - 12, addBtnH);
        drawGlassBox(guiGraphics, DRAWER_X + 6, addY, DRAWER_W - 12, addBtnH,
                addHover ? COL_BTN_HOVER : COL_BTN_BG, addHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component addLabel = Component.translatable("screen.rustmap.wp_add_here");
        guiGraphics.text(this.font, addLabel,
                DRAWER_X + (DRAWER_W - this.font.width(addLabel)) / 2,
                addY + 6, COL_TEXT_PRIMARY, true);
    }

    /** Draws a sleek 3px obsidian scrollbar when list content exceeds visible rows. */
    private static void drawScrollbar(
            GuiGraphicsExtractor guiGraphics,
            int topY,
            int bottomY,
            int totalItems,
            int visibleRows,
            int scrollOffset
    ) {
        if (totalItems <= visibleRows || bottomY <= topY + 8) {
            return;
        }
        int trackX = DRAWER_X + DRAWER_W - 5;
        int trackH = bottomY - topY - 4;
        guiGraphics.fill(trackX, topY + 2, trackX + 3, topY + 2 + trackH, COL_SWITCH_OFF);
        int thumbH = Math.max(16, (trackH * visibleRows) / totalItems);
        int maxScroll = Math.max(1, totalItems - visibleRows);
        int thumbY = topY + 2 + ((trackH - thumbH) * scrollOffset) / maxScroll;
        guiGraphics.fill(trackX, thumbY, trackX + 3, thumbY + thumbH, COL_BORDER_ACTIVE);
    }

    private void drawMiniAction(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            String text,
            boolean hover,
            int textColor
    ) {
        if (hover) {
            drawGlassBox(guiGraphics, x, y, w, h, COL_BTN_ACTIVE, COL_BORDER_ACTIVE);
        }
        guiGraphics.text(this.font, text, x + (w - this.font.width(text)) / 2, y + 3, textColor, false);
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

    private static void drawPillSwitch(GuiGraphicsExtractor guiGraphics, int x, int y, boolean on) {
        int track = on ? COL_SWITCH_ON : COL_SWITCH_OFF;
        int border = on ? COL_BORDER_ACTIVE : COL_BORDER;
        drawGlassBox(guiGraphics, x, y, 20, 10, track, border);
        int knobX = on ? (x + 11) : (x + 2);
        int knobColor = on ? COL_KNOB_ON : COL_KNOB_OFF;
        guiGraphics.fill(knobX, y + 2, knobX + 7, y + 8, knobColor);
    }

    private void renderWaypointDialog(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        guiGraphics.fill(0, 0, this.width, this.height, 0x8804060A);
        int x = (this.width - WP_DIALOG_W) / 2;
        int y = (this.height - WP_DIALOG_H) / 2;

        drawGlassBox(guiGraphics, x, y, WP_DIALOG_W, WP_DIALOG_H, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(x + 1, y + 1, x + WP_DIALOG_W - 1, y + 20, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + 20, x + WP_DIALOG_W - 1, y + 21, COL_BORDER);

        String title = Component.translatable("screen.rustmap.wp_dialog_title").getString()
                + "  (" + this.wpDialogX + ", " + this.wpDialogZ + ")";
        guiGraphics.text(this.font, title, x + 10, y + 6, COL_TEXT_PRIMARY, true);

        // Name input frame
        drawGlassBox(guiGraphics, x + 10, y + 27, WP_DIALOG_W - 20, 20, COL_INPUT_BG, COL_BORDER_ACTIVE);

        // 8 Color swatches
        int colorY = y + 55;
        for (int i = 0; i < Waypoint.PRESET_COLORS.length; i++) {
            int cx = x + 12 + i * 27;
            boolean sel = this.wpDialogColorIdx == i;
            guiGraphics.fill(cx - 1, colorY - 1, cx + 19, colorY + 19,
                    sel ? COL_ACCENT : COL_BORDER);
            guiGraphics.fill(cx + 1, colorY + 1, cx + 17, colorY + 17, Waypoint.PRESET_COLORS[i]);
        }

        // 8 Item icons
        int iconY = y + 83;
        for (int i = 0; i < Waypoint.PRESET_ICON_COUNT; i++) {
            int ix = x + 12 + i * 27;
            boolean sel = this.wpDialogIconIdx == i;
            drawGlassBox(guiGraphics, ix - 1, iconY - 1, 20, 20,
                    sel ? COL_BTN_ACTIVE : COL_BTN_BG, sel ? COL_ACCENT : COL_BORDER);
            drawScaledItem(guiGraphics, Waypoint.presetIcon(i), ix + 3, iconY + 3, 0.75f);
        }

        // Save / Cancel buttons
        int btnY = y + WP_DIALOG_H - 28;
        int btnW = (WP_DIALOG_W - 30) / 2;
        boolean saveHover = isInside(mouseX, mouseY, x + 10, btnY, btnW, 20);
        drawGlassBox(guiGraphics, x + 10, btnY, btnW, 20,
                saveHover ? COL_BTN_HOVER : COL_BTN_ACTIVE, saveHover ? COL_ACCENT : COL_BORDER_ACTIVE);
        Component saveLabel = Component.translatable("screen.rustmap.wp_save");
        guiGraphics.text(this.font, saveLabel, x + 10 + (btnW - this.font.width(saveLabel)) / 2,
                btnY + 6, COL_TEXT_PRIMARY, true);

        int cancelX = x + 20 + btnW;
        boolean cancelHover = isInside(mouseX, mouseY, cancelX, btnY, btnW, 20);
        drawGlassBox(guiGraphics, cancelX, btnY, btnW, 20,
                cancelHover ? COL_BTN_HOVER : COL_BTN_BG, cancelHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component cancelLabel = Component.translatable("screen.rustmap.wp_cancel");
        guiGraphics.text(this.font, cancelLabel, cancelX + (btnW - this.font.width(cancelLabel)) / 2,
                btnY + 6, COL_TEXT_SECONDARY, true);
    }

    private void renderStructWarnModal(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        guiGraphics.fill(0, 0, this.width, this.height, 0xA804060A);
        int x = (this.width - WARN_W) / 2;
        int y = (this.height - WARN_H) / 2;

        drawGlassBox(guiGraphics, x, y, WARN_W, WARN_H, COL_PANEL_BG, COL_WARN_ACCENT);
        guiGraphics.fill(x + 1, y + 1, x + WARN_W - 1, y + 22, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + 22, x + WARN_W - 1, y + 23, COL_BORDER);
        guiGraphics.text(
                this.font,
                Component.translatable("screen.rustmap.struct_warn_title"),
                x + 10,
                y + 7,
                COL_WARN_ACCENT,
                true
        );

        List<FormattedCharSequence> lines = this.font.split(
                Component.translatable("screen.rustmap.struct_warn_body"),
                WARN_W - 20
        );
        int ty = y + 30;
        for (FormattedCharSequence line : lines) {
            guiGraphics.text(this.font, line, x + 10, ty, COL_TEXT_PRIMARY, false);
            ty += 11;
        }

        int btnY = y + WARN_H - 28;
        int btnW = (WARN_W - 30) / 2;
        boolean okHover = isInside(mouseX, mouseY, x + 10, btnY, btnW, 20);
        drawGlassBox(guiGraphics, x + 10, btnY, btnW, 20,
                okHover ? COL_BTN_HOVER : COL_BTN_ACTIVE, okHover ? COL_WARN_ACCENT : COL_BORDER_ACTIVE);
        Component okLabel = Component.translatable("screen.rustmap.struct_warn_confirm");
        guiGraphics.text(this.font, okLabel, x + 10 + (btnW - this.font.width(okLabel)) / 2,
                btnY + 6, COL_TEXT_PRIMARY, true);

        int cancelX = x + 20 + btnW;
        boolean cancelHover = isInside(mouseX, mouseY, cancelX, btnY, btnW, 20);
        drawGlassBox(guiGraphics, cancelX, btnY, btnW, 20,
                cancelHover ? COL_BTN_HOVER : COL_BTN_BG, cancelHover ? COL_BORDER_ACTIVE : COL_BORDER);
        Component cancelLabel = Component.translatable("screen.rustmap.wp_cancel");
        guiGraphics.text(this.font, cancelLabel, cancelX + (btnW - this.font.width(cancelLabel)) / 2,
                btnY + 6, COL_TEXT_SECONDARY, true);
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
            double playerX,
            double playerZ,
            int mouseX,
            int mouseY
    ) {
        int dist = (int) Math.round(Math.hypot(marker.x() - playerX, marker.z() - playerZ));
        String coords = marker.hasY()
                ? String.format(Locale.ROOT, "%d, %d, %d", marker.x(), marker.y(), marker.z())
                : String.format(Locale.ROOT, "%d, %d", marker.x(), marker.z());
        String text = String.format(Locale.ROOT, "%s  •  %s  •  %dm", marker.title(), coords, dist);
        int tw = this.font.width(text) + 16;
        int tx = Math.min(this.width - tw - 8, mouseX + 12);
        int ty = Math.max(TOP_Y + TOP_H + 6, mouseY - 22);
        drawGlassBox(guiGraphics, tx, ty, tw, 18, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(tx + 1, ty + 1, tx + 3, ty + 17, marker.accentColor());
        guiGraphics.text(this.font, text, tx + 8, ty + 5, COL_TEXT_PRIMARY, true);
    }

    private Component linkedDimensionMenuLabel() {
        String dim = activeDimensionKey();
        if (dim.contains("nether")) {
            int owX = this.ctxWorldX * 8;
            int owZ = this.ctxWorldZ * 8;
            return Component.translatable("screen.rustmap.ctx_ow_coords", owX + ", " + owZ);
        }
        if (dim.endsWith("overworld")) {
            int nX = Math.floorDiv(this.ctxWorldX, 8);
            int nZ = Math.floorDiv(this.ctxWorldZ, 8);
            return Component.translatable("screen.rustmap.ctx_nether_coords", nX + ", " + nZ);
        }
        int dist0 = (int) Math.round(Math.hypot(this.ctxWorldX, this.ctxWorldZ));
        return Component.translatable("screen.rustmap.ctx_origin_dist", dist0 + "m");
    }

    private void renderContextMenu(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * CTX_ITEM_COUNT + 6;
        int x = this.ctxMenuX;
        int y = this.ctxMenuY;

        drawGlassBox(guiGraphics, x, y, CTX_MENU_W, menuH, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(x + 1, y + 1, x + CTX_MENU_W - 1, y + CTX_HEADER_H, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + CTX_HEADER_H, x + CTX_MENU_W - 1, y + CTX_HEADER_H + 1, COL_BORDER);
        String header = (this.ctxWorldY != StructurePin.SURFACE_Y_NONE)
                ? String.format(Locale.ROOT, "X %d, Y %d, Z %d", this.ctxWorldX, this.ctxWorldY, this.ctxWorldZ)
                : String.format(Locale.ROOT, "X %d, Z %d", this.ctxWorldX, this.ctxWorldZ);
        guiGraphics.text(this.font, header, x + 8, y + 6, COL_TEXT_SECONDARY, true);

        Component[] labels = {
                Component.translatable("screen.rustmap.ctx_teleport"),
                Component.translatable("screen.rustmap.ctx_add_waypoint"),
                Component.translatable("screen.rustmap.ctx_copy"),
                Component.translatable("screen.rustmap.ctx_center"),
                linkedDimensionMenuLabel()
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

    private List<BiomeCatalog.Entry> filteredBiomes(int dimId) {
        BiomeCatalog.Entry[] all = BiomeCatalog.forDimension(dimId);
        String query = this.searchBox != null ? this.searchBox.getValue().trim().toLowerCase(Locale.ROOT) : "";
        List<BiomeCatalog.Entry> list = new ArrayList<>(all.length);
        for (BiomeCatalog.Entry e : all) {
            if (query.isEmpty()
                    || e.displayName().toLowerCase(Locale.ROOT).contains(query)
                    || e.id().contains(query)) {
                list.add(e);
            }
        }
        return list;
    }

    private List<Waypoint> waypointsForDimension(String dimKey) {
        List<Waypoint> list = new ArrayList<>();
        for (Waypoint wp : this.waypoints) {
            if (wp.dimensionKey().equals(dimKey)) {
                list.add(wp);
            }
        }
        return list;
    }

    private List<DeathPoint> deathsForDimension(String dimKey) {
        List<DeathPoint> list = new ArrayList<>();
        for (DeathPoint dp : this.deathPoints) {
            if (dp.dimensionKey().equals(dimKey)) {
                list.add(dp);
            }
        }
        return list;
    }

    private boolean isPointerOverUi(double mx, double my) {
        if (this.ctxMenuOpen) {
            int menuH = CTX_HEADER_H + CTX_ITEM_H * CTX_ITEM_COUNT + 6;
            if (isInside(mx, my, this.ctxMenuX, this.ctxMenuY, CTX_MENU_W, menuH)) {
                return true;
            }
        }
        int topRightX = this.btnSettingsX + this.btnSettingsW;
        if (isInside(mx, my, PAD, TOP_Y, topRightX - PAD, TOP_H)) {
            return true;
        }
        if (this.infoPillW > 0 && isInside(mx, my, this.infoPillX, TOP_Y, this.infoPillW, TOP_H)) {
            return true;
        }
        if (this.drawerOpen) {
            return isInside(mx, my, DRAWER_X, DRAWER_Y, DRAWER_W, drawerHeight());
        }
        return false;
    }

    private String activeDimensionKey() {
        if (this.minecraft == null || this.minecraft.level == null) {
            return "minecraft:overworld";
        }
        return this.minecraft.level.dimension().identifier().toString();
    }

    private int activeDimensionId() {
        return LoadedChunkExtractor.resolveDimensionId(this.bridge, activeDimensionKey());
    }

    private void openWaypointDialog(int worldX, int worldZ) {
        this.wpDialogOpen = true;
        this.wpDialogX = worldX;
        this.wpDialogZ = worldZ;
        this.ctxMenuOpen = false;
        if (this.wpNameBox != null) {
            this.wpNameBox.setValue("");
        }
        syncEditBoxVisibility();
    }

    private void confirmCreateWaypoint() {
        String name = this.wpNameBox != null ? this.wpNameBox.getValue().trim() : "";
        if (name.isEmpty()) {
            name = "Point " + (this.waypoints.size() + 1);
        }
        int y = (this.minecraft != null && this.minecraft.player != null)
                ? (int) Math.floor(this.minecraft.player.getY())
                : 64;
        Waypoint created = Waypoint.create(
                name,
                activeDimensionKey(),
                this.wpDialogX,
                y,
                this.wpDialogZ,
                Waypoint.PRESET_COLORS[this.wpDialogColorIdx],
                this.wpDialogIconIdx
        );
        this.waypoints.add(0, created);
        this.onWaypointsChanged.run();
        this.wpDialogOpen = false;
        syncEditBoxVisibility();
        showToast(created.name() + " (" + created.x() + ", " + created.z() + ")");
    }

    /** Parses {@code "X Z"} or {@code "X, Z"} in the search box and jumps directly there (like mcseedshare). */
    private boolean tryJumpToTypedCoordinates() {
        if (this.searchBox == null) {
            return false;
        }
        String raw = this.searchBox.getValue().trim();
        if (raw.isEmpty()) {
            return false;
        }
        String[] parts = raw.replace(',', ' ').trim().split("\\s+");
        if (parts.length != 2 && parts.length != 3) {
            return false;
        }
        try {
            int tx = Integer.parseInt(parts[0]);
            int tz = Integer.parseInt(parts[parts.length - 1]);
            if (Math.abs(tx) > 30_000_000 || Math.abs(tz) > 30_000_000) {
                return false;
            }
            this.camera.centerOn(tx, tz);
            if (this.camera.blocksPerPixel() > 4.0) {
                this.camera.resetZoom();
            }
            this.searchBox.setFocused(false);
            showToast("X " + tx + ", Z " + tz);
            return true;
        } catch (NumberFormatException ignored) {
            return false;
        }
    }

    private void jumpToNearestFilteredStructure() {
        if (tryJumpToTypedCoordinates()) {
            return;
        }
        if (!this.config.enableStructurePrediction) {
            this.structWarnOpen = true;
            syncEditBoxVisibility();
            return;
        }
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

        if ((this.config.structureMask & queryMask) == 0) {
            this.config.structureMask |= queryMask;
            this.config.save();
        }

        int cx = (int) Math.floor(this.camera.centerX());
        int cz = (int) Math.floor(this.camera.centerZ());
        Optional<StructurePin> found = this.bridge.findNearestStructure(
                dimId, cx, cz, queryMask, this.config.structureSearchRadius);
        if (found.isPresent()) {
            StructurePin pin = found.get();
            this.camera.centerOn(pin.blockX(), pin.blockZ());
            if (this.camera.blocksPerPixel() > 8.0) {
                this.camera.resetZoom();
            }
            String name = formatStructureTitle(pin);
            showToast(name + " (" + pin.blockX() + ", " + pin.blockZ() + ")");
            if (this.searchBox != null) {
                this.searchBox.setFocused(false);
            }
        } else {
            showToast(Component.translatable("screen.rustmap.not_found_toast").getString());
        }
    }

    private void jumpToNearestBiome(BiomeCatalog.Entry biome) {
        if (this.activeSeed.isEmpty()) {
            showToast(Component.translatable("screen.rustmap.no_seed_toast").getString());
            return;
        }
        int dimId = activeDimensionId();
        int cx = (int) Math.floor(this.camera.centerX());
        int cz = (int) Math.floor(this.camera.centerZ());
        Optional<int[]> found = this.bridge.findNearestBiome(
                dimId, cx, cz, biome.id(), this.config.structureSearchRadius);
        if (found.isPresent()) {
            int bx = found.get()[0];
            int bz = found.get()[1];
            this.foundBiomeName = biome.displayName();
            this.foundBiomeX = bx;
            this.foundBiomeZ = bz;
            this.foundBiomeColor = biome.colorRgb();
            this.foundBiomeDim = dimId;
            this.camera.centerOn(bx, bz);
            if (this.camera.blocksPerPixel() > 8.0) {
                this.camera.resetZoom();
            }
            showToast(biome.displayName() + " (" + bx + ", " + bz + ")");
        } else {
            showToast(Component.translatable("screen.rustmap.biome_not_found").getString());
        }
    }

    private void showToast(String message) {
        this.statusToast = message;
        this.statusToastUntilNanos = System.nanoTime() + 3_000_000_000L;
    }

    private boolean handleWaypointDialogClick(double mx, double my) {
        int x = (this.width - WP_DIALOG_W) / 2;
        int y = (this.height - WP_DIALOG_H) / 2;
        if (!isInside(mx, my, x, y, WP_DIALOG_W, WP_DIALOG_H)) {
            this.wpDialogOpen = false;
            syncEditBoxVisibility();
            return true;
        }

        int colorY = y + 55;
        for (int i = 0; i < Waypoint.PRESET_COLORS.length; i++) {
            int cx = x + 12 + i * 27;
            if (isInside(mx, my, cx - 1, colorY - 1, 20, 20)) {
                playClickSound();
                this.wpDialogColorIdx = i;
                return true;
            }
        }

        int iconY = y + 83;
        for (int i = 0; i < Waypoint.PRESET_ICON_COUNT; i++) {
            int ix = x + 12 + i * 27;
            if (isInside(mx, my, ix - 1, iconY - 1, 20, 20)) {
                playClickSound();
                this.wpDialogIconIdx = i;
                return true;
            }
        }

        int btnY = y + WP_DIALOG_H - 28;
        int btnW = (WP_DIALOG_W - 30) / 2;
        if (isInside(mx, my, x + 10, btnY, btnW, 20)) {
            playClickSound();
            confirmCreateWaypoint();
            return true;
        }
        int cancelX = x + 20 + btnW;
        if (isInside(mx, my, cancelX, btnY, btnW, 20)) {
            playClickSound();
            this.wpDialogOpen = false;
            syncEditBoxVisibility();
            return true;
        }
        return false;
    }

    private boolean handleContextMenuClick(double mouseX, double mouseY) {
        int menuH = CTX_HEADER_H + CTX_ITEM_H * CTX_ITEM_COUNT + 6;
        if (!isInside(mouseX, mouseY, this.ctxMenuX, this.ctxMenuY, CTX_MENU_W, menuH)) {
            this.ctxMenuOpen = false;
            return false;
        }
        int relY = (int) mouseY - (this.ctxMenuY + CTX_HEADER_H + 3);
        int idx = relY >= 0 ? relY / CTX_ITEM_H : -1;
        this.ctxMenuOpen = false;

        if (idx >= 0 && idx < CTX_ITEM_COUNT) {
            playClickSound();
        }
        if (idx == 0) {
            teleportTo(this.ctxWorldX, this.ctxWorldY, this.ctxWorldZ);
        } else if (idx == 1) {
            openWaypointDialog(this.ctxWorldX, this.ctxWorldZ);
        } else if (idx == 2) {
            if (this.minecraft != null) {
                String clip = (this.ctxWorldY != StructurePin.SURFACE_Y_NONE)
                        ? (this.ctxWorldX + " " + this.ctxWorldY + " " + this.ctxWorldZ)
                        : (this.ctxWorldX + " " + this.ctxWorldZ);
                this.minecraft.keyboardHandler.setClipboard(clip);
                showToast(Component.translatable("screen.rustmap.copied_toast", clip).getString());
            }
        } else if (idx == 3) {
            this.camera.centerOn(this.ctxWorldX, this.ctxWorldZ);
        } else if (idx == 4 && this.minecraft != null) {
            String dim = activeDimensionKey();
            String clip;
            if (dim.contains("nether")) {
                clip = (this.ctxWorldX * 8) + " " + (this.ctxWorldZ * 8);
            } else if (dim.endsWith("overworld")) {
                clip = Math.floorDiv(this.ctxWorldX, 8) + " " + Math.floorDiv(this.ctxWorldZ, 8);
            } else {
                clip = this.ctxWorldX + " " + this.ctxWorldZ;
            }
            this.minecraft.keyboardHandler.setClipboard(clip);
            showToast(Component.translatable("screen.rustmap.copied_toast", clip).getString());
        }
        return true;
    }

    private void teleportTo(int blockX, int blockZ) {
        teleportTo(blockX, StructurePin.SURFACE_Y_NONE, blockZ);
    }

    private void teleportTo(int blockX, int explicitY, int blockZ) {
        Minecraft mc = this.minecraft;
        if (mc == null || mc.player == null || mc.level == null) {
            return;
        }
        String dimKey = mc.level.dimension().identifier().toString();
        int targetY;
        if (explicitY != StructurePin.SURFACE_Y_NONE) {
            targetY = explicitY + 2;
        } else if (dimKey.contains("nether")) {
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
            this.config.showRealChunks = !this.config.showRealChunks;
            this.config.save();
            return true;
        }
        if (isInside(mx, my, this.btnFilterX, TOP_Y, this.btnFilterW, TOP_H)) {
            playClickSound();
            this.drawerOpen = !this.drawerOpen;
            syncEditBoxVisibility();
            return true;
        }
        if (isInside(mx, my, this.btnInfoX, TOP_Y, this.btnInfoW, TOP_H)) {
            playClickSound();
            this.config.showDetails = !this.config.showDetails;
            this.config.save();
            return true;
        }
        if (isInside(mx, my, this.btnSettingsX, TOP_Y, this.btnSettingsW, TOP_H)) {
            playClickSound();
            if (this.minecraft != null) {
                this.minecraft.gui.setScreen(new RustMapConfigScreen(this, this.config, this::syncFromConfig));
            }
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

        if (!this.drawerOpen) {
            return false;
        }
        int drawerH = drawerHeight();
        if (!isInside(mx, my, DRAWER_X, DRAWER_Y, DRAWER_W, drawerH)) {
            return false;
        }

        // Tab clicks
        if (my < DRAWER_Y + TAB_H) {
            int tabW = DRAWER_W / 3;
            int clickedTab = Math.min(2, Math.max(0, (int) ((mx - DRAWER_X) / tabW)));
            if (clickedTab != this.activeTab) {
                playClickSound();
                this.activeTab = clickedTab;
                this.drawerScroll = 0;
                if (this.searchBox != null) {
                    this.searchBox.setValue("");
                }
                syncEditBoxVisibility();
            }
            return true;
        }

        int dimId = activeDimensionId();
        String dimKey = activeDimensionKey();
        if (this.activeTab == TAB_STRUCTURES) {
            return handleStructuresTabClick(mx, my, dimId, drawerH);
        }
        if (this.activeTab == TAB_BIOMES) {
            return handleBiomesTabClick(mx, my, dimId, drawerH);
        }
        return handleWaypointsTabClick(mx, my, dimKey, drawerH);
    }

    private boolean handleStructuresTabClick(double mx, double my, int dimId, int drawerH) {
        int topY = DRAWER_Y + TAB_H + 6;
        int overlayRows = (dimId == 0) ? 4 : 3;
        int bottomSectionH = overlayRows * ROW_H + 10;
        int listBottom = DRAWER_Y + drawerH - bottomSectionH;

        if (!this.config.enableStructurePrediction) {
            int cardH = Math.min(96, Math.max(66, listBottom - topY - 8));
            int enableY = topY + cardH - 24;
            if (isInside(mx, my, DRAWER_X + 12, enableY, DRAWER_W - 24, 18)) {
                playClickSound();
                this.structWarnOpen = true;
                syncEditBoxVisibility();
                return true;
            }
        } else {
            int findX = DRAWER_X + DRAWER_W - 48;
            if (isInside(mx, my, findX, topY, 42, 18)) {
                playClickSound();
                jumpToNearestFilteredStructure();
                return true;
            }
            int btnY = topY + 22;
            int halfW = (DRAWER_W - 18) / 2;
            List<Integer> kinds = filteredStructureKinds(dimId);
            if (isInside(mx, my, DRAWER_X + 6, btnY, halfW, 16)) {
                playClickSound();
                for (int kind : kinds) {
                    this.config.structureMask |= StructurePin.bit(kind);
                }
                this.config.save();
                return true;
            }
            int noneX = DRAWER_X + 12 + halfW;
            if (isInside(mx, my, noneX, btnY, halfW, 16)) {
                playClickSound();
                for (int kind : kinds) {
                    this.config.structureMask &= ~StructurePin.bit(kind);
                }
                this.config.save();
                return true;
            }

            int listTop = btnY + 20;
            int visibleRows = Math.max(1, (listBottom - listTop) / ROW_H);

            if (my >= listTop && my < listBottom) {
                int rowIdx = (int) ((my - listTop) / ROW_H);
                int idx = this.drawerScroll + rowIdx;
                if (rowIdx < visibleRows && idx >= 0 && idx < kinds.size()) {
                    playClickSound();
                    this.config.structureMask ^= StructurePin.bit(kinds.get(idx));
                    this.config.save();
                    return true;
                }
            }
        }

        int ovY = listBottom + 6;
        if (isInside(mx, my, DRAWER_X + 4, ovY, DRAWER_W - 8, ROW_H)) {
            playClickSound();
            this.config.showSpawn = !this.config.showSpawn;
            this.config.save();
            return true;
        }
        ovY += ROW_H;
        if (isInside(mx, my, DRAWER_X + 4, ovY, DRAWER_W - 8, ROW_H)) {
            playClickSound();
            this.config.showDeaths = !this.config.showDeaths;
            this.config.save();
            return true;
        }
        ovY += ROW_H;
        if (isInside(mx, my, DRAWER_X + 4, ovY, DRAWER_W - 8, ROW_H)) {
            playClickSound();
            this.config.showChunkGrid = !this.config.showChunkGrid;
            this.config.save();
            return true;
        }
        if (dimId == 0) {
            ovY += ROW_H;
            if (isInside(mx, my, DRAWER_X + 4, ovY, DRAWER_W - 8, ROW_H)) {
                playClickSound();
                this.config.showSlimeChunks = !this.config.showSlimeChunks;
                this.config.save();
                return true;
            }
        }
        return false;
    }

    private boolean handleBiomesTabClick(double mx, double my, int dimId, int drawerH) {
        int listTop = DRAWER_Y + TAB_H + 30;
        int listBottom = DRAWER_Y + drawerH - 6;
        if (my < listTop || my >= listBottom) {
            return false;
        }
        List<BiomeCatalog.Entry> biomes = filteredBiomes(dimId);
        int idx = this.drawerScroll + (int) ((my - listTop) / ROW_H);
        if (idx >= 0 && idx < biomes.size()) {
            playClickSound();
            jumpToNearestBiome(biomes.get(idx));
            return true;
        }
        return false;
    }

    private boolean handleWaypointsTabClick(double mx, double my, String dimKey, int drawerH) {
        int addBtnH = 20;
        int addY = DRAWER_Y + drawerH - addBtnH - 6;
        if (isInside(mx, my, DRAWER_X + 6, addY, DRAWER_W - 12, addBtnH)) {
            playClickSound();
            int px = (this.minecraft != null && this.minecraft.player != null)
                    ? (int) Math.floor(this.minecraft.player.getX())
                    : (int) Math.floor(this.camera.centerX());
            int pz = (this.minecraft != null && this.minecraft.player != null)
                    ? (int) Math.floor(this.minecraft.player.getZ())
                    : (int) Math.floor(this.camera.centerZ());
            openWaypointDialog(px, pz);
            return true;
        }

        int listTop = DRAWER_Y + TAB_H + 6;
        int listBottom = addY - 4;
        if (my < listTop || my >= listBottom) {
            return true;
        }
        List<Waypoint> dimWaypoints = waypointsForDimension(dimKey);
        List<DeathPoint> dimDeaths = deathsForDimension(dimKey);
        int totalRows = dimWaypoints.size() + dimDeaths.size();
        int rowH = ROW_H + 2;
        int idx = this.drawerScroll + (int) ((my - listTop) / rowH);
        if (idx < 0 || idx >= totalRows) {
            return true;
        }

        int delX = DRAWER_X + DRAWER_W - 22;
        playClickSound();
        if (idx < dimWaypoints.size()) {
            Waypoint wp = dimWaypoints.get(idx);
            int visX = delX - 18;
            int tpX = visX - 22;
            if (mx >= delX) {
                this.waypoints.removeIf(w -> w.id().equals(wp.id()));
                this.onWaypointsChanged.run();
            } else if (mx >= visX) {
                for (int i = 0; i < this.waypoints.size(); i++) {
                    if (this.waypoints.get(i).id().equals(wp.id())) {
                        this.waypoints.set(i, wp.withVisible(!wp.visible()));
                        break;
                    }
                }
                this.onWaypointsChanged.run();
            } else if (mx >= tpX) {
                teleportTo(wp.x(), wp.z());
            } else {
                this.camera.centerOn(wp.x(), wp.z());
                if (this.camera.blocksPerPixel() > 4.0) {
                    this.camera.resetZoom();
                }
            }
        } else {
            DeathPoint dp = dimDeaths.get(idx - dimWaypoints.size());
            int dTpX = delX - 24;
            if (mx >= delX) {
                this.onDeleteDeath.accept(dp);
            } else if (mx >= dTpX) {
                teleportTo(dp.x(), dp.z());
            } else {
                this.camera.centerOn(dp.x(), dp.z());
                if (this.camera.blocksPerPixel() > 4.0) {
                    this.camera.resetZoom();
                }
            }
        }
        return true;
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
        if (this.structWarnOpen) {
            if (event.isLeftMouse()) {
                double mx = event.x();
                double my = event.y();
                int x = (this.width - WARN_W) / 2;
                int y = (this.height - WARN_H) / 2;
                int btnY = y + WARN_H - 28;
                int btnW = (WARN_W - 30) / 2;
                if (isInside(mx, my, x + 10, btnY, btnW, 20)) {
                    playClickSound();
                    this.config.enableStructurePrediction = true;
                    this.config.structureDisclaimerAccepted = true;
                    this.config.save();
                    this.structWarnOpen = false;
                    syncFromConfig();
                    return true;
                }
                if (isInside(mx, my, x + 20 + btnW, btnY, btnW, 20)
                        || !isInside(mx, my, x, y, WARN_W, WARN_H)) {
                    playClickSound();
                    this.structWarnOpen = false;
                    syncEditBoxVisibility();
                    return true;
                }
            }
            return true;
        }
        if (this.wpDialogOpen) {
            if (event.isLeftMouse()) {
                if (handleWaypointDialogClick(event.x(), event.y())) {
                    return true;
                }
                return super.mouseClicked(event, isDoubleClick);
            }
            return true;
        }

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
            if (!this.wpDialogOpen
                    && !this.structWarnOpen
                    && !this.rmbDragged
                    && !isPointerOverUi(event.x(), event.y())) {
                playClickSound();
                int menuH = CTX_HEADER_H + CTX_ITEM_H * CTX_ITEM_COUNT + 6;
                this.ctxWorldX = this.camera.screenToBlockX(event.x(), this.width);
                this.ctxWorldY = StructurePin.SURFACE_Y_NONE;
                this.ctxWorldZ = this.camera.screenToBlockZ(event.y(), this.height);
                // Snap RMB target to hovered structure pin (preserving exact underground Y!)
                if (this.config.enableStructurePrediction && !this.cachedStructures.isEmpty()) {
                    double bpp = this.camera.blocksPerPixel();
                    double halfW = this.width * 0.5;
                    double halfH = this.height * 0.5;
                    for (StructurePin pin : this.cachedStructures) {
                        int sx = (int) Math.round(halfW + (pin.blockX() - this.camera.centerX()) / bpp);
                        int sy = (int) Math.round(halfH + (pin.blockZ() - this.camera.centerZ()) / bpp);
                        if (Math.abs(event.x() - sx) <= 10 && Math.abs(event.y() - sy) <= 10) {
                            this.ctxWorldX = pin.blockX();
                            this.ctxWorldY = pin.startY();
                            this.ctxWorldZ = pin.blockZ();
                            break;
                        }
                    }
                }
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
        if (this.wpDialogOpen || this.structWarnOpen) {
            return super.mouseDragged(event, dragX, dragY);
        }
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
            if (isPointerOverUi(event.x(), event.y())) {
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
        if (this.wpDialogOpen || this.structWarnOpen) {
            return true;
        }
        if (this.drawerOpen && isInside(mouseX, mouseY, DRAWER_X, DRAWER_Y, DRAWER_W, drawerHeight())) {
            this.drawerScroll = Math.max(0, this.drawerScroll - (int) Math.signum(scrollY));
            return true;
        }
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
        if (this.structWarnOpen) {
            if (key == InputConstants.KEY_ESCAPE) {
                this.structWarnOpen = false;
                syncEditBoxVisibility();
                return true;
            }
            return true;
        }
        if (this.wpDialogOpen) {
            if (key == InputConstants.KEY_RETURN || key == InputConstants.KEY_NUMPADENTER) {
                playClickSound();
                confirmCreateWaypoint();
                return true;
            }
            if (key == InputConstants.KEY_ESCAPE) {
                this.wpDialogOpen = false;
                syncEditBoxVisibility();
                return true;
            }
            return super.keyPressed(event);
        }

        if (this.searchBox != null && this.searchBox.isFocused()) {
            if (key == InputConstants.KEY_RETURN || key == InputConstants.KEY_NUMPADENTER) {
                playClickSound();
                if (tryJumpToTypedCoordinates()) {
                    return true;
                }
                if (this.activeTab == TAB_STRUCTURES) {
                    jumpToNearestFilteredStructure();
                } else if (this.activeTab == TAB_BIOMES) {
                    List<BiomeCatalog.Entry> matched = filteredBiomes(activeDimensionId());
                    if (!matched.isEmpty()) {
                        jumpToNearestBiome(matched.get(0));
                    }
                }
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
        if (this.drawerOpen && key == InputConstants.KEY_ESCAPE) {
            this.drawerOpen = false;
            syncEditBoxVisibility();
            return true;
        }

        if (this.toggleMapKey != null && this.toggleMapKey.matches(event)) {
            onClose();
            return true;
        }
        if (key == InputConstants.KEY_C) {
            playClickSound();
            this.config.showRealChunks = !this.config.showRealChunks;
            this.config.save();
            return true;
        }
        if (key == InputConstants.KEY_G) {
            playClickSound();
            this.config.showChunkGrid = !this.config.showChunkGrid;
            this.config.save();
            return true;
        }
        if (key == InputConstants.KEY_F) {
            playClickSound();
            this.drawerOpen = !this.drawerOpen;
            syncEditBoxVisibility();
            return true;
        }
        if (key == InputConstants.KEY_I) {
            playClickSound();
            this.config.showDetails = !this.config.showDetails;
            this.config.save();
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
