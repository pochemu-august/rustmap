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
 * Fullscreen infinite 2D Seed &amp; Terrain Atlas with an immersive MinecraftSearch-inspired
 * dark-emerald floating HUD:
 * <ul>
 *   <li>Dynamic top/left world coordinate rulers ({@code X →}, {@code Z ↓}).</li>
 *   <li>Top-left floating bar: clickable Seed pill, 3-dimension preview switcher
 *       (Overworld / Nether / End), inline {@code X / Z / Go!} coordinate jump, and Center button.</li>
 *   <li>Left floating tool rail with animated slide-out drawer (Structures, Biomes, Waypoints, Settings).</li>
 *   <li>Right floating layer &amp; zoom dock (Top-Down Terrain View {@code T}, Real Chunks {@code C},
 *       Chunk Grid {@code G}, Slime Chunks, Spawn, Deaths, Telemetry {@code I}, and {@code +/-} zoom).</li>
 *   <li>Bottom-center 1-click Structure Quick-Filter dock + live Cursor Biome Swatch pill.</li>
 *   <li>Smooth cursor-anchored exponential zoom, fly-to transitions, and radar target pulses.</li>
 * </ul>
 */
@Environment(EnvType.CLIENT)
public final class WorldMapScreen extends Screen {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);
    private static final double KEY_PAN_PIXELS_PER_SEC = 460.0;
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
    private static final long PULSE_DURATION_NANOS = 2_400_000_000L;

    // MinecraftSearch Dark-Obsidian & Emerald Design Tokens
    private static final int COL_PANEL_BG = 0xEC0D1117;
    private static final int COL_PANEL_HEADER = 0xF4151B24;
    private static final int COL_INPUT_BG = 0xF2080B10;
    private static final int COL_SHADOW = 0x58000000;
    private static final int COL_BEVEL_TOP = 0x1AFFFFFF;
    private static final int COL_BORDER = 0xFF242E3D;
    private static final int COL_BORDER_ACTIVE = 0xFF475569;
    private static final int COL_BTN_BG = 0xE8121720;
    private static final int COL_BTN_HOVER = 0xF41D2533;
    private static final int COL_BTN_ACTIVE = 0xF41B2838;
    private static final int COL_EMERALD = 0xFF22C55E;
    private static final int COL_EMERALD_DARK = 0xEA15803D;
    private static final int COL_EMERALD_HOVER = 0xF216A34A;
    private static final int COL_EMERALD_GLOW = 0x4022C55E;
    private static final int COL_ACCENT = 0xFFE2E8F0;
    private static final int COL_TEXT_PRIMARY = 0xFFF1F5F9;
    private static final int COL_TEXT_SECONDARY = 0xFF94A3B8;
    private static final int COL_SWITCH_OFF = 0xFF1D2430;
    private static final int COL_SWITCH_ON = 0xFF16A34A;
    private static final int COL_KNOB_OFF = 0xFF64748B;
    private static final int COL_KNOB_ON = 0xFFF8FAFC;
    private static final int COL_SPAWN_ACCENT = 0xFF22C55E;
    private static final int COL_DEATH_ACCENT = 0xFFEF4444;
    private static final int COL_WARN_ACCENT = 0xFFF59E0B;

    // Layout metrics
    private static final int RULER_THICKNESS = 13;
    private static final int TOP_BAR_X = RULER_THICKNESS + 7;
    private static final int TOP_BAR_Y = RULER_THICKNESS + 5;
    private static final int TOP_BAR_H = 22;
    private static final int RAIL_X = TOP_BAR_X;
    private static final int RAIL_Y = TOP_BAR_Y + TOP_BAR_H + 8;
    private static final int RAIL_BTN = 24;
    private static final int RAIL_GAP = 4;
    private static final int DRAWER_BASE_X = RAIL_X + RAIL_BTN + 6;
    private static final int DRAWER_Y = RAIL_Y;
    private static final int DRAWER_W = 214;
    private static final int DRAWER_HEADER_H = 20;
    private static final int ROW_H = 20;
    private static final int RIGHT_BTN = 24;
    private static final int RIGHT_GAP = 4;
    private static final int BOTTOM_TILE = 22;
    private static final int BOTTOM_GAP = 3;
    private static final int CTX_MENU_W = 186;
    private static final int CTX_HEADER_H = 19;
    private static final int CTX_ITEM_H = 20;
    private static final int CTX_ITEM_COUNT = 5;
    private static final int WP_DIALOG_W = 236;
    private static final int WP_DIALOG_H = 148;
    private static final int WARN_W = 316;
    private static final int WARN_H = 130;

    private static final int TAB_STRUCTURES = 0;
    private static final int TAB_BIOMES = 1;
    private static final int TAB_WAYPOINTS = 2;

    // Cached Minecraft ItemStacks for all 26 structure & feature kinds + UI dock icons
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
    private static final ItemStack[] DIM_ICONS = {
            new ItemStack(Items.GRASS_BLOCK),
            new ItemStack(Items.NETHERRACK),
            new ItemStack(Items.END_STONE)
    };
    private static final ItemStack ICON_TERRAIN = new ItemStack(Items.MOSS_BLOCK);
    private static final ItemStack ICON_CHUNKS = new ItemStack(Items.BRICKS);
    private static final ItemStack ICON_SPAWN = new ItemStack(Items.COMPASS);
    private static final ItemStack ICON_DEATH = new ItemStack(Items.SKELETON_SKULL);
    private static final ItemStack ICON_GRID = new ItemStack(Items.IRON_BARS);
    private static final ItemStack ICON_SLIME = new ItemStack(Items.SLIME_BALL);
    private static final ItemStack ICON_INFO = new ItemStack(Items.SPYGLASS);
    private static final ItemStack ICON_STRUCTS_TAB = new ItemStack(Items.CHEST);
    private static final ItemStack ICON_BIOMES_TAB = new ItemStack(Items.FILLED_MAP);
    private static final ItemStack ICON_POINTS_TAB = new ItemStack(Items.NETHER_STAR);
    private static final ItemStack ICON_SETTINGS = new ItemStack(Items.COMPARATOR);

    private static final int[] RULER_STEPS = {
            16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768, 65536, 262144, 1048576
    };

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

    // Preview dimension state (-1 until initialized from player's dimension)
    private int viewDimId = -1;

    // Drawer & animations
    private boolean drawerOpen;
    private float drawerSlideAnim;
    private boolean structWarnOpen;
    private int pendingEnableKindAfterWarn = -1;
    private int activeTab = TAB_STRUCTURES;
    private int drawerScroll;
    private int bottomDockScroll;
    private long lastFrameNanos;
    private String lastRenderErrorKey = "";
    private String statusToast = "";
    private long statusToastUntilNanos;

    // Animated radar target pulse (triggered on Go!, Find Structure, or Find Biome)
    private int pulseWorldX;
    private int pulseWorldZ;
    private int pulseDimId = Integer.MIN_VALUE;
    private int pulseColor = COL_EMERALD;
    private long pulseStartNanos;
    private long pulseUntilNanos;

    // Temporary pin shown after Biome Finder locates a biome
    private String foundBiomeName;
    private int foundBiomeX;
    private int foundBiomeZ;
    private int foundBiomeColor;
    private int foundBiomeDim = Integer.MIN_VALUE;

    // Styled EditBoxes
    private EditBox coordXBox;
    private EditBox coordZBox;
    private EditBox searchBox;
    private EditBox wpNameBox;

    // Top-left bar layout bounds
    private int seedPillX;
    private int seedPillW;
    private int dimBarX;
    private int coordBarX;
    private int coordBarW;
    private int goBtnX;
    private int goBtnW;
    private int centerBtnX;

    // Bottom quick-structure dock layout bounds
    private int bottomDockX;
    private int bottomDockY;
    private int bottomDockW;
    private int bottomDockVisibleCount;
    private boolean bottomDockHasPaging;

    // Top-right telemetry pill bounds
    private int infoPillX;
    private int infoPillW;

    // Waypoint creation modal state
    private boolean wpDialogOpen;
    private int wpDialogX;
    private int wpDialogZ;
    private int wpDialogColorIdx;
    private int wpDialogIconIdx;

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
    private int cachedCursorSwatch = 0xFF475569;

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
        if (this.viewDimId < 0 && this.minecraft != null && this.minecraft.level != null) {
            String dimKey = this.minecraft.level.dimension().identifier().toString();
            this.viewDimId = LoadedChunkExtractor.resolveDimensionId(this.bridge, dimKey);
        } else if (this.viewDimId < 0) {
            this.viewDimId = 0;
        }

        computeTopBarLayout();

        // Top-left inline X / Z coordinate jump inputs (MinecraftSearch style)
        this.coordXBox = new EditBox(
                this.font,
                this.coordBarX + 16,
                TOP_BAR_Y + 7,
                46,
                12,
                Component.literal("X")
        );
        this.coordXBox.setBordered(false);
        this.coordXBox.setMaxLength(11);
        this.coordXBox.setTextColor(COL_TEXT_PRIMARY);
        this.coordXBox.setHint(Component.literal("0"));
        addRenderableWidget(this.coordXBox);

        this.coordZBox = new EditBox(
                this.font,
                this.coordBarX + 76,
                TOP_BAR_Y + 7,
                46,
                12,
                Component.literal("Z")
        );
        this.coordZBox.setBordered(false);
        this.coordZBox.setMaxLength(11);
        this.coordZBox.setTextColor(COL_TEXT_PRIMARY);
        this.coordZBox.setHint(Component.literal("0"));
        addRenderableWidget(this.coordZBox);

        // Side drawer search box
        this.searchBox = new EditBox(
                this.font,
                DRAWER_BASE_X + 10,
                DRAWER_Y + DRAWER_HEADER_H + 10,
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

        // Waypoint modal name input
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

    private void computeTopBarLayout() {
        int x = TOP_BAR_X;
        String seedText = this.activeSeed.isPresent()
                ? (Component.translatable("screen.rustmap.seed_label").getString()
                        + ": " + this.activeSeed.getAsLong())
                : Component.translatable("screen.rustmap.no_seed_toast").getString();
        if (this.font.width(seedText) > 165) {
            seedText = this.font.plainSubstrByWidth(seedText, 159) + "..";
        }
        this.seedPillX = x;
        this.seedPillW = this.font.width(seedText) + 14;
        x += this.seedPillW + 5;

        this.dimBarX = x;
        x += (22 * 3 + 4) + 5;

        this.coordBarX = x;
        this.goBtnW = Math.max(28, this.font.width(Component.translatable("screen.rustmap.go")) + 10);
        this.coordBarW = 126;
        this.goBtnX = this.coordBarX + this.coordBarW + 3;
        this.centerBtnX = this.goBtnX + this.goBtnW + 4;
    }

    private void syncEditBoxVisibility() {
        boolean modalBlocking = this.wpDialogOpen || this.structWarnOpen;
        boolean showTopCoords = !modalBlocking && (this.centerBtnX + 24 < this.width - 40);
        if (this.coordXBox != null && this.coordZBox != null) {
            this.coordXBox.setVisible(showTopCoords);
            this.coordXBox.active = showTopCoords;
            this.coordZBox.setVisible(showTopCoords);
            this.coordZBox.active = showTopCoords;
            if (!showTopCoords) {
                this.coordXBox.setFocused(false);
                this.coordZBox.setFocused(false);
            }
        }

        boolean showSearch = this.drawerOpen
                && this.drawerSlideAnim > 0.85f
                && !modalBlocking
                && ((this.activeTab == TAB_STRUCTURES && this.config.enableStructurePrediction)
                        || this.activeTab == TAB_BIOMES);
        if (this.searchBox != null) {
            this.searchBox.setVisible(showSearch);
            this.searchBox.active = showSearch;
            this.searchBox.setPosition(currentDrawerX() + 10, DRAWER_Y + DRAWER_HEADER_H + 10);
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

    private int currentDrawerX() {
        float t = this.drawerSlideAnim;
        float ease = 1.0f - (1.0f - t) * (1.0f - t) * (1.0f - t);
        int hiddenX = -DRAWER_W - 8;
        return Math.round(hiddenX + (DRAWER_BASE_X - hiddenX) * ease);
    }

    private void playClickSound() {
        if (this.config.enableUiSounds && this.minecraft != null) {
            this.minecraft.getSoundManager().play(
                    SimpleSoundInstance.forUI(SoundEvents.UI_BUTTON_CLICK)
            );
        }
    }

    private static String dimensionKeyForId(int dimId) {
        return switch (dimId) {
            case 1 -> "minecraft:the_nether";
            case 2 -> "minecraft:the_end";
            default -> "minecraft:overworld";
        };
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

        // Advance smooth camera glide & drawer slide animations
        this.camera.tickSmooth(dt);
        float prevSlide = this.drawerSlideAnim;
        float targetSlide = this.drawerOpen ? 1.0f : 0.0f;
        if (Math.abs(targetSlide - this.drawerSlideAnim) > 0.004f) {
            float step = (float) Math.min(1.0, dt * 8.5);
            this.drawerSlideAnim += (targetSlide - this.drawerSlideAnim) * step;
        } else {
            this.drawerSlideAnim = targetSlide;
        }
        if ((prevSlide <= 0.85f) != (this.drawerSlideAnim <= 0.85f)) {
            syncEditBoxVisibility();
        }

        boolean typing = this.wpDialogOpen
                || this.structWarnOpen
                || (this.searchBox != null && this.searchBox.isFocused())
                || (this.coordXBox != null && this.coordXBox.isFocused())
                || (this.coordZBox != null && this.coordZBox.isFocused());
        if (!typing) {
            pollContinuousKeyboardNavigation(dt);
        }

        LocalPlayer player = mc.player;
        ClientLevel level = mc.level;
        String playerDimKey = level.dimension().identifier().toString();
        int playerDimId = LoadedChunkExtractor.resolveDimensionId(this.bridge, playerDimKey);
        if (this.viewDimId < 0) {
            this.viewDimId = playerDimId;
        }
        int dimId = this.viewDimId;
        String viewDimKey = (dimId == playerDimId) ? playerDimKey : dimensionKeyForId(dimId);

        double px = player.getX();
        double py = player.getY();
        double pz = player.getZ();
        float pYaw = player.getYRot();
        float pPitch = player.getXRot();
        PlayerInfo playerInfo;
        if (this.cachedPlayerInfo != null
                && playerDimId == this.lastPlayerDim
                && Double.compare(px, this.lastPlayerX) == 0
                && Double.compare(py, this.lastPlayerY) == 0
                && Double.compare(pz, this.lastPlayerZ) == 0
                && Float.compare(pYaw, this.lastPlayerYaw) == 0
                && Float.compare(pPitch, this.lastPlayerPitch) == 0) {
            playerInfo = this.cachedPlayerInfo;
        } else {
            playerInfo = this.bridge.updatePlayer(px, py, pz, pYaw, pPitch, playerDimId);
            this.cachedPlayerInfo = playerInfo;
            this.lastPlayerDim = playerDimId;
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
        if (this.config.showTerrainView) {
            overlayFlags |= NativeBridge.OVERLAY_TERRAIN_VIEW;
        }

        double arrowX = (dimId == playerDimId) ? px : 1.0e12;
        double arrowZ = (dimId == playerDimId) ? pz : 1.0e12;

        // 1. Render 2D atlas (Terrain View or Biome Palette + LOD Pyramid + smooth Real Chunks).
        CacheStats frameStats = null;
        try {
            frameStats = this.map2dRenderer.render2d(
                    guiGraphics,
                    this.bridge,
                    this.camera,
                    dimId,
                    overlayFlags,
                    arrowX,
                    arrowZ,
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

        // Subtle atmospheric framing vignette around the map edges
        renderEdgeVignette(guiGraphics);

        int mouseX = guiGraphics.mouseX();
        int mouseY = guiGraphics.mouseY();
        computeBottomDockLayout(dimId);
        boolean pointerOverUi = this.wpDialogOpen || this.structWarnOpen || isPointerOverUi(mouseX, mouseY);

        // 2. Render radar target pulse + structure, biome, spawn, death, and waypoint pins.
        if (now < this.pulseUntilNanos && this.pulseDimId == dimId) {
            renderTargetRadarPulse(guiGraphics, now);
        }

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
            HoveredMarker sp = renderSpawnMarker(guiGraphics, level, viewDimKey, mouseX, mouseY, pointerOverUi);
            if (sp != null) {
                hovered = sp;
            }
        }
        if (this.config.showDeaths && !this.deathPoints.isEmpty()) {
            HoveredMarker dp = renderDeathMarkers(guiGraphics, viewDimKey, mouseX, mouseY, pointerOverUi);
            if (dp != null) {
                hovered = dp;
            }
        }
        HoveredMarker wpHover = renderWaypointMarkers(guiGraphics, viewDimKey, mouseX, mouseY, pointerOverUi);
        if (wpHover != null) {
            hovered = wpHover;
        }

        // 3. MinecraftSearch Coordinate Rulers (Top X-axis & Left Z-axis)
        renderCoordinateRulers(guiGraphics);

        // 4. Floating HUD Docks: Top-Left Command Bar, Left Tool Rail + Slide Drawer,
        //    Right Layer & Zoom Dock, and Bottom Quick-Structure Dock + Cursor Swatch Pill.
        String dockTooltip = null;
        int dockTooltipX = mouseX;
        int dockTooltipY = mouseY;
        boolean dockTooltipLeft = false;

        String tTop = renderTopCommandBar(guiGraphics, playerDimId, playerInfo, frameStats, mouseX, mouseY);
        if (tTop != null) {
            dockTooltip = tTop;
            dockTooltipY = TOP_BAR_Y + TOP_BAR_H + 5;
        }

        String tLeft = renderLeftToolRail(guiGraphics, mouseX, mouseY);
        if (tLeft != null) {
            dockTooltip = tLeft;
            dockTooltipX = RAIL_X + RAIL_BTN + 6;
            dockTooltipY = mouseY - 8;
        }

        if (this.drawerSlideAnim > 0.01f) {
            renderSideDrawer(guiGraphics, dimId, viewDimKey, mouseX, mouseY);
        }

        String tRight = renderRightLayerAndZoomDock(guiGraphics, dimId, mouseX, mouseY);
        if (tRight != null) {
            dockTooltip = tRight;
            dockTooltipX = this.width - RULER_THICKNESS - RIGHT_BTN - 12;
            dockTooltipY = mouseY - 8;
            dockTooltipLeft = true;
        }

        // Bottom cursor biome pill & quick-structure bar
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
            this.cachedCursorSwatch = this.cachedCursorBiome
                    .map(BiomeCatalog::colorForId)
                    .orElse(0xFF475569);
        }
        String tBottom = renderBottomStructureDock(guiGraphics, dimId, mouseX, mouseY);
        if (tBottom != null) {
            dockTooltip = tBottom;
            dockTooltipY = this.bottomDockY - 22;
        }
        renderBottomCursorPill(guiGraphics, cursorBlockX, cursorBlockZ);

        // 5. Tooltips & Toasts
        if (dockTooltip != null && !this.ctxMenuOpen && !this.wpDialogOpen && !this.structWarnOpen) {
            int tw = this.font.width(dockTooltip) + 12;
            int tx = dockTooltipLeft ? (dockTooltipX - tw) : Math.min(this.width - tw - 6, dockTooltipX);
            tx = Math.max(6, tx);
            int ty = Math.max(RULER_THICKNESS + 4, Math.min(this.height - 24, dockTooltipY));
            drawElevatedGlass(guiGraphics, tx, ty, tw, 17, COL_PANEL_BG, COL_BORDER_ACTIVE);
            guiGraphics.text(this.font, dockTooltip, tx + 6, ty + 5, COL_TEXT_PRIMARY, true);
        } else if (hovered != null && !this.ctxMenuOpen && !pointerOverUi) {
            double refX = (dimId == playerDimId) ? px : this.camera.centerX();
            double refZ = (dimId == playerDimId) ? pz : this.camera.centerZ();
            renderMarkerTooltip(guiGraphics, hovered, refX, refZ, mouseX, mouseY);
        }

        if (!this.statusToast.isEmpty() && now < this.statusToastUntilNanos) {
            int tw = this.font.width(this.statusToast) + 18;
            int tx = (this.width - tw) / 2;
            int ty = TOP_BAR_Y + TOP_BAR_H + 8;
            drawElevatedGlass(guiGraphics, tx, ty, tw, 20, COL_PANEL_BG, COL_EMERALD);
            guiGraphics.fill(tx + 1, ty + 1, tx + 3, ty + 19, COL_EMERALD);
            guiGraphics.text(this.font, this.statusToast, tx + 10, ty + 6, COL_TEXT_PRIMARY, true);
        }

        // 6. Modals & Context Menu
        if (this.ctxMenuOpen && !this.wpDialogOpen && !this.structWarnOpen) {
            renderContextMenu(guiGraphics, mouseX, mouseY);
        }
        if (this.wpDialogOpen) {
            renderWaypointDialog(guiGraphics, mouseX, mouseY);
        }
        if (this.structWarnOpen) {
            renderStructWarnModal(guiGraphics, mouseX, mouseY);
        }

        super.extractRenderState(guiGraphics);
    }

    private void renderEdgeVignette(GuiGraphicsExtractor guiGraphics) {
        guiGraphics.fillGradient(0, 0, this.width, 34, 0x5004060A, 0x0004060A);
        guiGraphics.fillGradient(0, this.height - 42, this.width, this.height, 0x0004060A, 0x6404060A);
    }

    private void renderCoordinateRulers(GuiGraphicsExtractor guiGraphics) {
        double bpp = this.camera.blocksPerPixel();
        int step = RULER_STEPS[RULER_STEPS.length - 1];
        for (int candidate : RULER_STEPS) {
            if (candidate / bpp >= 68.0) {
                step = candidate;
                break;
            }
        }

        // Top X-axis strip & Left Z-axis strip
        guiGraphics.fill(0, 0, this.width, RULER_THICKNESS, 0xCC090C11);
        guiGraphics.fill(0, RULER_THICKNESS, RULER_THICKNESS, this.height, 0xCC090C11);
        guiGraphics.fill(0, RULER_THICKNESS, this.width, RULER_THICKNESS + 1, 0x66242E3D);
        guiGraphics.fill(RULER_THICKNESS, RULER_THICKNESS, RULER_THICKNESS + 1, this.height, 0x66242E3D);

        double halfW = this.width * 0.5;
        double halfH = this.height * 0.5;
        int minX = this.camera.screenToBlockX(RULER_THICKNESS, this.width);
        int maxX = this.camera.screenToBlockX(this.width, this.width);
        long firstX = Math.floorDiv((long) minX, step) * step;

        for (long wx = firstX; wx <= maxX; wx += step) {
            int sx = (int) Math.round(halfW + (wx - this.camera.centerX()) / bpp);
            if (sx < RULER_THICKNESS + 4 || sx > this.width - 8) {
                continue;
            }
            boolean isZero = wx == 0L;
            guiGraphics.fill(sx, RULER_THICKNESS - 4, sx + 1, RULER_THICKNESS,
                    isZero ? COL_EMERALD : COL_BORDER_ACTIVE);
            if (isZero) {
                guiGraphics.fill(sx, RULER_THICKNESS + 1, sx + 1, this.height, 0x2422C55E);
            }
            String label = isZero ? "X →" : formatRulerNumber(wx);
            int lw = this.font.width(label);
            guiGraphics.text(this.font, label, sx - lw / 2, 3,
                    isZero ? COL_EMERALD : COL_TEXT_SECONDARY, false);
        }

        int minZ = this.camera.screenToBlockZ(RULER_THICKNESS, this.height);
        int maxZ = this.camera.screenToBlockZ(this.height, this.height);
        long firstZ = Math.floorDiv((long) minZ, step) * step;
        for (long wz = firstZ; wz <= maxZ; wz += step) {
            int sy = (int) Math.round(halfH + (wz - this.camera.centerZ()) / bpp);
            if (sy < RULER_THICKNESS + 6 || sy > this.height - 8) {
                continue;
            }
            boolean isZero = wz == 0L;
            guiGraphics.fill(RULER_THICKNESS - 4, sy, RULER_THICKNESS, sy + 1,
                    isZero ? COL_EMERALD : COL_BORDER_ACTIVE);
            if (isZero) {
                guiGraphics.fill(RULER_THICKNESS + 1, sy, this.width, sy + 1, 0x2422C55E);
            } else {
                // Minor tick mark
                guiGraphics.fill(RULER_THICKNESS - 2, sy, RULER_THICKNESS, sy + 1, 0x88475569);
            }
        }
        guiGraphics.text(this.font, "Z", 4, this.height / 2 - 4, COL_TEXT_SECONDARY, false);
    }

    private static String formatRulerNumber(long val) {
        if (Math.abs(val) >= 1_000_000L && val % 100_000L == 0L) {
            return String.format(Locale.ROOT, "%.1fM", val / 1_000_000.0);
        }
        if (Math.abs(val) >= 10_000L && val % 1_000L == 0L) {
            return (val / 1_000L) + "k";
        }
        return Long.toString(val);
    }

    private void renderTargetRadarPulse(GuiGraphicsExtractor guiGraphics, long nowNanos) {
        float progress = (float) (nowNanos - this.pulseStartNanos) / PULSE_DURATION_NANOS;
        if (progress < 0.0f || progress >= 1.0f) {
            return;
        }
        double bpp = this.camera.blocksPerPixel();
        int sx = (int) Math.round(this.width * 0.5 + (this.pulseWorldX - this.camera.centerX()) / bpp);
        int sy = (int) Math.round(this.height * 0.5 + (this.pulseWorldZ - this.camera.centerZ()) / bpp);
        if (sx < -64 || sx > this.width + 64 || sy < -64 || sy > this.height + 64) {
            return;
        }

        for (int ring = 0; ring < 2; ring++) {
            float t = (progress * 1.4f - ring * 0.28f);
            if (t <= 0.0f || t >= 1.0f) {
                continue;
            }
            float ease = 1.0f - (1.0f - t) * (1.0f - t);
            int radius = Math.round(8 + ease * 26);
            int alpha = Math.round((1.0f - t) * 210.0f);
            int col = (alpha << 24) | (this.pulseColor & 0x00FFFFFF);
            drawHollowRect(guiGraphics, sx - radius, sy - radius, radius * 2 + 1, radius * 2 + 1, col);
        }
    }

    private void triggerTargetPulse(int worldX, int worldZ, int dimId, int color) {
        this.pulseWorldX = worldX;
        this.pulseWorldZ = worldZ;
        this.pulseDimId = dimId;
        this.pulseColor = color;
        this.pulseStartNanos = System.nanoTime();
        this.pulseUntilNanos = this.pulseStartNanos + PULSE_DURATION_NANOS;
    }

    private String renderTopCommandBar(
            GuiGraphicsExtractor guiGraphics,
            int playerDimId,
            PlayerInfo info,
            CacheStats stats,
            int mouseX,
            int mouseY
    ) {
        String hoveredTip = null;

        // 1. Seed Pill (click to copy)
        String seedText = this.activeSeed.isPresent()
                ? (Component.translatable("screen.rustmap.seed_label").getString()
                        + ": " + this.activeSeed.getAsLong())
                : Component.translatable("screen.rustmap.no_seed_toast").getString();
        if (this.font.width(seedText) > 165) {
            seedText = this.font.plainSubstrByWidth(seedText, 159) + "..";
        }
        boolean seedHover = isInside(mouseX, mouseY, this.seedPillX, TOP_BAR_Y, this.seedPillW, TOP_BAR_H);
        drawElevatedGlass(
                guiGraphics,
                this.seedPillX,
                TOP_BAR_Y,
                this.seedPillW,
                TOP_BAR_H,
                seedHover ? COL_BTN_HOVER : COL_PANEL_BG,
                seedHover ? COL_EMERALD : COL_BORDER
        );
        guiGraphics.text(
                this.font,
                seedText,
                this.seedPillX + 7,
                TOP_BAR_Y + 7,
                seedHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                true
        );

        // 2. 3-Dimension Switcher ([Overworld] [Nether] [The End])
        int dimGroupW = 22 * 3 + 4;
        drawElevatedGlass(guiGraphics, this.dimBarX, TOP_BAR_Y, dimGroupW, TOP_BAR_H, COL_PANEL_BG, COL_BORDER);
        String[] dimTipKeys = {
                "screen.rustmap.dim_overworld",
                "screen.rustmap.dim_nether",
                "screen.rustmap.dim_end"
        };
        for (int d = 0; d < 3; d++) {
            int dx = this.dimBarX + 2 + d * 22;
            int dy = TOP_BAR_Y + 2;
            boolean active = this.viewDimId == d;
            boolean hov = isInside(mouseX, mouseY, dx, dy, 20, 18);
            if (active) {
                guiGraphics.fill(dx, dy, dx + 20, dy + 18, COL_EMERALD_DARK);
                drawHollowRect(guiGraphics, dx, dy, 20, 18, COL_EMERALD);
            } else if (hov) {
                guiGraphics.fill(dx, dy, dx + 20, dy + 18, COL_BTN_HOVER);
            }
            drawScaledItem(guiGraphics, DIM_ICONS[d], dx + 4, dy + 3, 0.75f);
            if (d == playerDimId) {
                guiGraphics.fill(dx + 15, dy + 2, dx + 18, dy + 5, COL_TEXT_PRIMARY);
            }
            if (hov) {
                hoveredTip = Component.translatable(dimTipKeys[d]).getString();
            }
        }

        // 3. Inline X / Z / Go! + Center on Player (if window wide enough)
        if (this.coordXBox != null && this.coordXBox.isVisible()) {
            boolean xFoc = this.coordXBox.isFocused();
            boolean zFoc = this.coordZBox != null && this.coordZBox.isFocused();
            drawElevatedGlass(
                    guiGraphics,
                    this.coordBarX,
                    TOP_BAR_Y,
                    this.coordBarW,
                    TOP_BAR_H,
                    COL_INPUT_BG,
                    (xFoc || zFoc) ? COL_EMERALD : COL_BORDER
            );
            guiGraphics.text(this.font, "X", this.coordBarX + 6, TOP_BAR_Y + 7, COL_TEXT_SECONDARY, false);
            guiGraphics.fill(this.coordBarX + 63, TOP_BAR_Y + 4, this.coordBarX + 64, TOP_BAR_Y + TOP_BAR_H - 4,
                    COL_BORDER);
            guiGraphics.text(this.font, "Z", this.coordBarX + 68, TOP_BAR_Y + 7, COL_TEXT_SECONDARY, false);

            // Emerald "Go!" button
            boolean goHover = isInside(mouseX, mouseY, this.goBtnX, TOP_BAR_Y, this.goBtnW, TOP_BAR_H);
            drawElevatedGlass(
                    guiGraphics,
                    this.goBtnX,
                    TOP_BAR_Y,
                    this.goBtnW,
                    TOP_BAR_H,
                    goHover ? COL_EMERALD_HOVER : COL_EMERALD_DARK,
                    COL_EMERALD
            );
            Component goLabel = Component.translatable("screen.rustmap.go");
            guiGraphics.text(
                    this.font,
                    goLabel,
                    this.goBtnX + (this.goBtnW - this.font.width(goLabel)) / 2,
                    TOP_BAR_Y + 7,
                    COL_TEXT_PRIMARY,
                    true
            );

            // Crosshair Center-on-Player button
            boolean cHover = isInside(mouseX, mouseY, this.centerBtnX, TOP_BAR_Y, TOP_BAR_H, TOP_BAR_H);
            drawElevatedGlass(
                    guiGraphics,
                    this.centerBtnX,
                    TOP_BAR_Y,
                    TOP_BAR_H,
                    TOP_BAR_H,
                    cHover ? COL_BTN_HOVER : COL_PANEL_BG,
                    cHover ? COL_EMERALD : COL_BORDER
            );
            drawCrosshairIcon(guiGraphics, this.centerBtnX + TOP_BAR_H / 2, TOP_BAR_Y + TOP_BAR_H / 2,
                    cHover ? COL_EMERALD : COL_TEXT_PRIMARY);
            if (cHover) {
                hoveredTip = Component.translatable("screen.rustmap.center_player").getString();
            }
        }

        // 4. Optional Top-Right Telemetry Pill
        this.infoPillW = 0;
        if (this.config.showDetails) {
            int pending = this.extractor.pendingCount();
            String modeTag = this.config.showTerrainView ? "Terrain" : "Biome";
            String telemetry = String.format(
                    Locale.ROOT,
                    "%s  •  %d, %d, %d  •  %d ch (+%d)  •  %d tiles  •  %.1f b/px",
                    modeTag,
                    info.blockX(),
                    info.blockY(),
                    info.blockZ(),
                    stats.cachedChunks(),
                    pending,
                    stats.cachedTiles(),
                    this.camera.blocksPerPixel()
            );
            int tw = this.font.width(telemetry) + 16;
            int tx = this.width - tw - 10;
            int leftClear = (this.coordXBox != null && this.coordXBox.isVisible())
                    ? (this.centerBtnX + TOP_BAR_H + 8)
                    : (this.dimBarX + dimGroupW + 8);
            if (tx > leftClear) {
                this.infoPillX = tx;
                this.infoPillW = tw;
                drawElevatedGlass(guiGraphics, tx, TOP_BAR_Y, tw, TOP_BAR_H, COL_PANEL_BG, COL_BORDER);
                guiGraphics.text(this.font,
                        telemetry, tx + 8, TOP_BAR_Y + 7, COL_TEXT_SECONDARY, true);
            }
        }

        return hoveredTip;
    }

    private static void drawCrosshairIcon(GuiGraphicsExtractor g, int cx, int cy, int col) {
        drawHollowRect(g, cx - 4, cy - 4, 9, 9, col);
        g.fill(cx, cy - 6, cx + 1, cy - 3, col);
        g.fill(cx, cy + 4, cx + 1, cy + 7, col);
        g.fill(cx - 6, cy, cx - 3, cy + 1, col);
        g.fill(cx + 4, cy, cx + 7, cy + 1, col);
        g.fill(cx, cy, cx + 1, cy + 1, col);
    }

    private String renderLeftToolRail(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        ItemStack[] icons = {ICON_STRUCTS_TAB, ICON_BIOMES_TAB, ICON_POINTS_TAB, ICON_SETTINGS};
        String[] tipKeys = {
                "screen.rustmap.tab_structures",
                "screen.rustmap.tab_biomes",
                "screen.rustmap.tab_waypoints",
                "screen.rustmap.settings"
        };
        String hoveredTip = null;

        for (int i = 0; i < 4; i++) {
            int by = RAIL_Y + i * (RAIL_BTN + RAIL_GAP);
            boolean active = i < 3 && this.drawerOpen && this.activeTab == i;
            boolean hov = isInside(mouseX, mouseY, RAIL_X, by, RAIL_BTN, RAIL_BTN);
            drawDockIconButton(guiGraphics, RAIL_X, by, RAIL_BTN, icons[i], active, hov);
            if (hov) {
                hoveredTip = Component.translatable(tipKeys[i]).getString();
            }
        }
        return hoveredTip;
    }

    private int rightDockX() {
        return this.width - 10 - RIGHT_BTN;
    }

    private String renderRightLayerAndZoomDock(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int mouseX,
            int mouseY
    ) {
        int rx = rightDockX();
        int y = RAIL_Y;
        String hoveredTip = null;

        // 0: Terrain View <-> Classic Biome Palette (T)
        boolean hov0 = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_TERRAIN, this.config.showTerrainView, hov0);
        if (hov0) {
            hoveredTip = Component.translatable(
                    this.config.showTerrainView
                            ? "screen.rustmap.terrain_view"
                            : "screen.rustmap.biome_view"
            ).getString();
        }
        y += RIGHT_BTN + RIGHT_GAP;

        // 1: Real Explored Chunks Overlay (C)
        boolean hov1 = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_CHUNKS, this.config.showRealChunks, hov1);
        if (hov1) {
            hoveredTip = Component.translatable("screen.rustmap.real_chunks_layer").getString();
        }
        y += RIGHT_BTN + RIGHT_GAP;

        // 2: Chunk & Region Grid (G)
        boolean hov2 = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_GRID, this.config.showChunkGrid, hov2);
        if (hov2) {
            hoveredTip = Component.translatable("screen.rustmap.chunk_grid").getString();
        }
        y += RIGHT_BTN + RIGHT_GAP;

        // 3: Slime Chunks (Overworld only)
        if (dimId == 0) {
            boolean hovSlime = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
            drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_SLIME, this.config.showSlimeChunks, hovSlime);
            if (hovSlime) {
                hoveredTip = Component.translatable("screen.rustmap.slime_chunks").getString();
            }
            y += RIGHT_BTN + RIGHT_GAP;
        }

        // 4: World Spawn
        boolean hovSpawn = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_SPAWN, this.config.showSpawn, hovSpawn);
        if (hovSpawn) {
            hoveredTip = Component.translatable("screen.rustmap.world_spawn").getString();
        }
        y += RIGHT_BTN + RIGHT_GAP;

        // 5: Death Points
        boolean hovDeaths = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_DEATH, this.config.showDeaths, hovDeaths);
        if (hovDeaths) {
            hoveredTip = Component.translatable("screen.rustmap.death_points").getString();
        }
        y += RIGHT_BTN + RIGHT_GAP;

        // 6: Telemetry HUD (I)
        boolean hovInfo = isInside(mouseX, mouseY, rx, y, RIGHT_BTN, RIGHT_BTN);
        drawDockIconButton(guiGraphics, rx, y, RIGHT_BTN, ICON_INFO, this.config.showDetails, hovInfo);
        if (hovInfo) {
            hoveredTip = Component.translatable("screen.rustmap.telemetry_toggle").getString();
        }

        // Bottom-right Zoom [+] / [-] buttons
        int zoomInY = this.height - 10 - RIGHT_BTN * 2 - 3;
        int zoomOutY = this.height - 10 - RIGHT_BTN;
        if (zoomInY > y + RIGHT_BTN + 8) {
            boolean zInHov = isInside(mouseX, mouseY, rx, zoomInY, RIGHT_BTN, RIGHT_BTN);
            drawElevatedGlass(guiGraphics, rx, zoomInY, RIGHT_BTN, RIGHT_BTN,
                    zInHov ? COL_BTN_HOVER : COL_PANEL_BG, zInHov ? COL_EMERALD : COL_BORDER);
            guiGraphics.text(this.font, "+", rx + (RIGHT_BTN - this.font.width("+")) / 2,
                    zoomInY + 8, zInHov ? COL_EMERALD : COL_TEXT_PRIMARY, true);
            if (zInHov) {
                hoveredTip = Component.translatable("screen.rustmap.zoom_in").getString();
            }

            boolean zOutHov = isInside(mouseX, mouseY, rx, zoomOutY, RIGHT_BTN, RIGHT_BTN);
            drawElevatedGlass(guiGraphics, rx, zoomOutY, RIGHT_BTN, RIGHT_BTN,
                    zOutHov ? COL_BTN_HOVER : COL_PANEL_BG, zOutHov ? COL_EMERALD : COL_BORDER);
            guiGraphics.text(this.font, "−", rx + (RIGHT_BTN - this.font.width("−")) / 2,
                    zoomOutY + 8, zOutHov ? COL_EMERALD : COL_TEXT_PRIMARY, true);
            if (zOutHov) {
                hoveredTip = Component.translatable("screen.rustmap.zoom_out").getString();
            }
        }

        return hoveredTip;
    }

    private static void drawDockIconButton(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int size,
            ItemStack icon,
            boolean active,
            boolean hovered
    ) {
        int bg = active ? COL_EMERALD_DARK : (hovered ? COL_BTN_HOVER : COL_PANEL_BG);
        int border = active ? COL_EMERALD : (hovered ? COL_BORDER_ACTIVE : COL_BORDER);
        if (active) {
            guiGraphics.fill(x - 1, y - 1, x + size + 1, y + size + 1, COL_EMERALD_GLOW);
        }
        drawElevatedGlass(guiGraphics, x, y, size, size, bg, border);
        drawScaledItem(guiGraphics, icon, x + (size - 12) / 2, y + (size - 12) / 2, 0.75f);
    }

    private void computeBottomDockLayout(int dimId) {
        int[] kinds = StructurePin.kindsForDimension(dimId);
        int maxAvailW = Math.max(140, this.width - 108);
        int step = BOTTOM_TILE + BOTTOM_GAP;
        int fullW = kinds.length * step - BOTTOM_GAP + 10;
        if (fullW <= maxAvailW) {
            this.bottomDockHasPaging = false;
            this.bottomDockVisibleCount = kinds.length;
            this.bottomDockScroll = 0;
            this.bottomDockW = fullW;
        } else {
            this.bottomDockHasPaging = true;
            int innerAvail = maxAvailW - 42;
            this.bottomDockVisibleCount = Math.max(3, (innerAvail + BOTTOM_GAP) / step);
            int maxScroll = Math.max(0, kinds.length - this.bottomDockVisibleCount);
            this.bottomDockScroll = Math.max(0, Math.min(this.bottomDockScroll, maxScroll));
            this.bottomDockW = this.bottomDockVisibleCount * step - BOTTOM_GAP + 42;
        }
        this.bottomDockX = (this.width - this.bottomDockW) / 2;
        this.bottomDockY = this.height - 10 - (BOTTOM_TILE + 6);
    }

    private String renderBottomStructureDock(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            int mouseX,
            int mouseY
    ) {
        int[] kinds = StructurePin.kindsForDimension(dimId);
        if (kinds.length == 0) {
            return null;
        }
        int dockH = BOTTOM_TILE + 6;
        drawElevatedGlass(
                guiGraphics,
                this.bottomDockX,
                this.bottomDockY,
                this.bottomDockW,
                dockH,
                COL_PANEL_BG,
                COL_BORDER
        );

        int tileStartX = this.bottomDockX + 5;
        if (this.bottomDockHasPaging) {
            boolean canLeft = this.bottomDockScroll > 0;
            boolean hovL = isInside(mouseX, mouseY, this.bottomDockX + 3, this.bottomDockY + 3, 14, BOTTOM_TILE);
            guiGraphics.text(this.font, "‹", this.bottomDockX + 8, this.bottomDockY + 9,
                    canLeft ? (hovL ? COL_EMERALD : COL_TEXT_PRIMARY) : COL_SWITCH_OFF, true);

            int rightArrX = this.bottomDockX + this.bottomDockW - 17;
            boolean canRight = this.bottomDockScroll + this.bottomDockVisibleCount < kinds.length;
            boolean hovR = isInside(mouseX, mouseY, rightArrX, this.bottomDockY + 3, 14, BOTTOM_TILE);
            guiGraphics.text(this.font, "›", rightArrX + 5, this.bottomDockY + 9,
                    canRight ? (hovR ? COL_EMERALD : COL_TEXT_PRIMARY) : COL_SWITCH_OFF, true);
            tileStartX = this.bottomDockX + 21;
        }

        String hoveredTip = null;
        int step = BOTTOM_TILE + BOTTOM_GAP;
        int end = Math.min(kinds.length, this.bottomDockScroll + this.bottomDockVisibleCount);
        for (int i = this.bottomDockScroll; i < end; i++) {
            int kind = kinds[i];
            int tx = tileStartX + (i - this.bottomDockScroll) * step;
            int ty = this.bottomDockY + 3;
            boolean enabled = this.config.enableStructurePrediction
                    && (this.config.structureMask & StructurePin.bit(kind)) != 0;
            boolean hov = isInside(mouseX, mouseY, tx, ty, BOTTOM_TILE, BOTTOM_TILE);
            int accent = StructurePin.accentColor(kind);

            int bg = enabled ? 0xD815241D : (hov ? COL_BTN_HOVER : COL_BTN_BG);
            int border = enabled ? COL_EMERALD : (hov ? accent : COL_BORDER);
            drawGlassBox(guiGraphics, tx, ty, BOTTOM_TILE, BOTTOM_TILE, bg, border);
            if (enabled) {
                guiGraphics.fill(tx + 3, ty + BOTTOM_TILE - 2, tx + BOTTOM_TILE - 3, ty + BOTTOM_TILE - 1,
                        COL_EMERALD);
            }
            drawScaledItem(guiGraphics, STRUCTURE_ICONS[kind], tx + 5, ty + 5, 0.75f);

            if (hov) {
                String name = Component.translatable(StructurePin.translationKey(kind)).getString();
                if (!this.config.enableStructurePrediction) {
                    name = name + "  •  "
                            + Component.translatable("screen.rustmap.click_enable_structs").getString();
                }
                hoveredTip = name;
            }
        }
        return hoveredTip;
    }

    private void renderBottomCursorPill(
            GuiGraphicsExtractor guiGraphics,
            int cursorX,
            int cursorZ
    ) {
        String biomeDisplay = this.cachedCursorBiome
                .map(WorldMapScreen::formatBiomeName)
                .orElse("No seed");
        String coordsPart = String.format(Locale.ROOT, "X: %d   Z: %d", cursorX, cursorZ);
        int coordsW = this.font.width(coordsPart);
        int biomeW = this.font.width(biomeDisplay);
        int pillW = coordsW + 24 + biomeW + 14;
        int px = (this.width - pillW) / 2;
        int py = this.bottomDockY - 22;

        drawElevatedGlass(guiGraphics, px, py, pillW, 18, COL_PANEL_BG, COL_BORDER);
        guiGraphics.text(this.font, coordsPart, px + 7, py + 5, COL_TEXT_PRIMARY, true);

        // Live colored biome swatch square `■` (MinecraftSearch style)
        int swX = px + 7 + coordsW + 8;
        int swY = py + 5;
        guiGraphics.fill(swX - 1, swY - 1, swX + 8, swY + 8, COL_BORDER_ACTIVE);
        guiGraphics.fill(swX, swY, swX + 7, swY + 7, this.cachedCursorSwatch);
        guiGraphics.text(this.font, biomeDisplay, swX + 11, py + 5, COL_TEXT_SECONDARY, true);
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
            boolean isHov = !pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9;
            drawMapIconBadge(guiGraphics, icon, sx, sy, accent, isHov);

            if (isHov) {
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
        guiGraphics.fill(sx - 7, sy - 7, sx + 8, sy + 8, COL_SHADOW);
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
        boolean isHov = !pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9;
        drawMapIconBadge(guiGraphics, ICON_SPAWN, sx, sy, COL_SPAWN_ACCENT, isHov);
        if (isHov) {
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
            boolean isHov = !pointerOverUi && Math.abs(mouseX - sx) <= 9 && Math.abs(mouseY - sy) <= 9;
            drawMapIconBadge(guiGraphics, ICON_DEATH, sx, sy, COL_DEATH_ACCENT, isHov);
            if (isHov) {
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
            boolean isHov = !pointerOverUi && Math.abs(mouseX - sx) <= 10 && Math.abs(mouseY - sy) <= 10;
            drawMapIconBadge(guiGraphics, wp.iconStack(), sx, sy, wp.color(), isHov);
            int lw = this.font.width(wp.name()) + 6;
            guiGraphics.fill(sx - lw / 2, sy + 10, sx + lw / 2, sy + 21, 0xCC0B0D12);
            guiGraphics.text(this.font, wp.name(), sx - lw / 2 + 3, sy + 12, COL_TEXT_PRIMARY, false);

            if (isHov) {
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
            int accentBorder,
            boolean hovered
    ) {
        int lift = hovered ? 1 : 0;
        int y = cy - lift;
        if (hovered) {
            int halo = (0x55 << 24) | (accentBorder & 0x00FFFFFF);
            guiGraphics.fill(cx - 10, y - 10, cx + 11, y + 11, halo);
        }
        guiGraphics.fill(cx - 8, y - 7, cx + 10, y + 10, COL_SHADOW);
        guiGraphics.fill(cx - 8, y - 8, cx + 9, y + 9, hovered ? 0xFFFFFFFF : accentBorder);
        guiGraphics.fill(cx - 7, y - 7, cx + 8, y + 8, 0xF00B0E14);
        drawScaledItem(guiGraphics, icon, cx - 6, y - 6, 0.75f);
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

    private int drawerHeight() {
        return Math.min(324, Math.max(180, this.bottomDockY - DRAWER_Y - 28));
    }

    private void renderSideDrawer(
            GuiGraphicsExtractor guiGraphics,
            int dimId,
            String dimKey,
            int mouseX,
            int mouseY
    ) {
        int dx = currentDrawerX();
        int drawerH = drawerHeight();
        drawElevatedGlass(guiGraphics, dx, DRAWER_Y, DRAWER_W, drawerH, COL_PANEL_BG, COL_BORDER_ACTIVE);

        // Header bar with active section title & close [×] button
        String[] titles = {
                "screen.rustmap.tab_structures",
                "screen.rustmap.tab_biomes",
                "screen.rustmap.tab_waypoints"
        };
        guiGraphics.fill(dx + 1, DRAWER_Y + 1, dx + DRAWER_W - 1, DRAWER_Y + DRAWER_HEADER_H, COL_PANEL_HEADER);
        guiGraphics.fill(dx + 1, DRAWER_Y + DRAWER_HEADER_H - 1, dx + 44, DRAWER_Y + DRAWER_HEADER_H, COL_EMERALD);
        guiGraphics.fill(dx + 44, DRAWER_Y + DRAWER_HEADER_H - 1, dx + DRAWER_W - 1, DRAWER_Y + DRAWER_HEADER_H,
                COL_BORDER);
        guiGraphics.text(
                this.font,
                Component.translatable(titles[this.activeTab]),
                dx + 9,
                DRAWER_Y + 6,
                COL_TEXT_PRIMARY,
                true
        );

        int closeX = dx + DRAWER_W - 18;
        boolean closeHov = isInside(mouseX, mouseY, closeX, DRAWER_Y + 2, 16, 16);
        guiGraphics.text(this.font, "×", closeX + 5, DRAWER_Y + 6,
                closeHov ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, false);

        if (this.activeTab == TAB_STRUCTURES) {
            renderStructuresTab(guiGraphics, dx, dimId, drawerH, mouseX, mouseY);
        } else if (this.activeTab == TAB_BIOMES) {
            renderBiomesTab(guiGraphics, dx, dimId, drawerH, mouseX, mouseY);
        } else {
            renderWaypointsTab(guiGraphics, dx, dimKey, drawerH, mouseX, mouseY);
        }
    }

    private void renderStructuresTab(
            GuiGraphicsExtractor guiGraphics,
            int dx,
            int dimId,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        int topY = DRAWER_Y + DRAWER_HEADER_H + 6;
        int listBottom = DRAWER_Y + drawerH - 6;

        if (!this.config.enableStructurePrediction) {
            int cardH = Math.min(104, Math.max(70, listBottom - topY - 4));
            drawGlassBox(guiGraphics, dx + 6, topY, DRAWER_W - 12, cardH,
                    COL_PANEL_HEADER, COL_BORDER_ACTIVE);
            List<FormattedCharSequence> lines = this.font.split(
                    Component.translatable("screen.rustmap.struct_disabled_hint"),
                    DRAWER_W - 24
            );
            int ty = topY + 8;
            for (FormattedCharSequence line : lines) {
                guiGraphics.text(this.font, line, dx + 12, ty, COL_TEXT_SECONDARY, false);
                ty += 10;
            }
            int enableY = topY + cardH - 24;
            boolean enableHover = isInside(mouseX, mouseY, dx + 12, enableY, DRAWER_W - 24, 18);
            drawGlassBox(guiGraphics, dx + 12, enableY, DRAWER_W - 24, 18,
                    enableHover ? COL_BTN_HOVER : COL_BTN_ACTIVE,
                    enableHover ? COL_WARN_ACCENT : COL_BORDER_ACTIVE);
            Component enableLabel = Component.translatable("screen.rustmap.struct_enable_btn");
            guiGraphics.text(this.font, enableLabel,
                    dx + (DRAWER_W - this.font.width(enableLabel)) / 2,
                    enableY + 5, COL_WARN_ACCENT, true);
            return;
        }

        boolean searchFocused = this.searchBox != null && this.searchBox.isFocused();
        drawGlassBox(guiGraphics, dx + 6, topY, DRAWER_W - 58, 18,
                COL_INPUT_BG, searchFocused ? COL_EMERALD : COL_BORDER);

        int findX = dx + DRAWER_W - 48;
        boolean findHover = isInside(mouseX, mouseY, findX, topY, 42, 18);
        drawGlassBox(guiGraphics, findX, topY, 42, 18,
                findHover ? COL_EMERALD_HOVER : COL_EMERALD_DARK, COL_EMERALD);
        Component findLabel = Component.translatable("screen.rustmap.find");
        guiGraphics.text(this.font, findLabel, findX + (42 - this.font.width(findLabel)) / 2,
                topY + 5, COL_TEXT_PRIMARY, true);

        int btnY = topY + 22;
        int halfW = (DRAWER_W - 18) / 2;
        boolean allHover = isInside(mouseX, mouseY, dx + 6, btnY, halfW, 16);
        drawGlassBox(guiGraphics, dx + 6, btnY, halfW, 16,
                allHover ? COL_BTN_HOVER : COL_BTN_BG, allHover ? COL_EMERALD : COL_BORDER);
        Component allLabel = Component.translatable("screen.rustmap.all");
        guiGraphics.text(this.font, allLabel, dx + 6 + (halfW - this.font.width(allLabel)) / 2,
                btnY + 4, allHover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

        int noneX = dx + 12 + halfW;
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
                    dx,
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
        drawScrollbar(guiGraphics, dx, listTop, listBottom, kinds.size(), visibleRows, this.drawerScroll);
    }

    private void renderBiomesTab(
            GuiGraphicsExtractor guiGraphics,
            int dx,
            int dimId,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        int topY = DRAWER_Y + DRAWER_HEADER_H + 6;
        boolean searchFocused = this.searchBox != null && this.searchBox.isFocused();
        drawGlassBox(guiGraphics, dx + 6, topY, DRAWER_W - 12, 18,
                COL_INPUT_BG, searchFocused ? COL_EMERALD : COL_BORDER);

        int listTop = topY + 24;
        int listBottom = DRAWER_Y + drawerH - 6;
        int visibleRows = Math.max(1, (listBottom - listTop) / ROW_H);
        List<BiomeCatalog.Entry> biomes = filteredBiomes(dimId);
        int maxScroll = Math.max(0, biomes.size() - visibleRows);
        this.drawerScroll = Math.max(0, Math.min(this.drawerScroll, maxScroll));

        int y = listTop;
        for (int i = this.drawerScroll; i < Math.min(biomes.size(), this.drawerScroll + visibleRows); i++) {
            BiomeCatalog.Entry entry = biomes.get(i);
            boolean hover = isInside(mouseX, mouseY, dx + 4, y, DRAWER_W - 8, ROW_H);
            if (hover) {
                guiGraphics.fill(dx + 4, y, dx + DRAWER_W - 4, y + ROW_H, COL_BTN_HOVER);
            }
            guiGraphics.fill(dx + 10, y + 5, dx + 20, y + 15, COL_BORDER_ACTIVE);
            guiGraphics.fill(dx + 11, y + 6, dx + 19, y + 14, entry.colorRgb());
            guiGraphics.text(
                    this.font,
                    entry.displayName(),
                    dx + 26,
                    y + 6,
                    hover ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                    true
            );
            y += ROW_H;
        }
        drawScrollbar(guiGraphics, dx, listTop, listBottom, biomes.size(), visibleRows, this.drawerScroll);
    }

    private void renderWaypointsTab(
            GuiGraphicsExtractor guiGraphics,
            int dx,
            String dimKey,
            int drawerH,
            int mouseX,
            int mouseY
    ) {
        List<Waypoint> dimWaypoints = waypointsForDimension(dimKey);
        List<DeathPoint> dimDeaths = deathsForDimension(dimKey);
        int totalRows = dimWaypoints.size() + dimDeaths.size();

        int listTop = DRAWER_Y + DRAWER_HEADER_H + 6;
        int addBtnH = 20;
        int listBottom = DRAWER_Y + drawerH - addBtnH - 10;
        int rowH = ROW_H + 2;
        int visibleRows = Math.max(1, (listBottom - listTop) / rowH);
        int maxScroll = Math.max(0, totalRows - visibleRows);
        this.drawerScroll = Math.max(0, Math.min(this.drawerScroll, maxScroll));

        if (totalRows == 0) {
            Component empty = Component.translatable("screen.rustmap.wp_empty");
            guiGraphics.text(this.font, empty, dx + 10, listTop + 10, COL_TEXT_SECONDARY, false);
        } else {
            int y = listTop;
            int endIdx = Math.min(totalRows, this.drawerScroll + visibleRows);
            for (int i = this.drawerScroll; i < endIdx; i++) {
                boolean hover = isInside(mouseX, mouseY, dx + 4, y, DRAWER_W - 10, rowH);
                if (hover) {
                    guiGraphics.fill(dx + 4, y, dx + DRAWER_W - 6, y + rowH, COL_BTN_HOVER);
                }
                int delX = dx + DRAWER_W - 22;
                int visX = delX - 18;
                int tpX = visX - 22;

                if (i < dimWaypoints.size()) {
                    Waypoint wp = dimWaypoints.get(i);
                    guiGraphics.fill(dx + 4, y + 3, dx + 6, y + rowH - 3, wp.color());
                    drawScaledItem(guiGraphics, wp.iconStack(), dx + 9, y + 5, 0.75f);
                    String label = wp.name();
                    if (this.font.width(label) > 98) {
                        label = this.font.plainSubstrByWidth(label, 92) + "..";
                    }
                    guiGraphics.text(this.font, label, dx + 26, y + 7,
                            wp.visible() ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY, true);

                    drawMiniAction(guiGraphics, tpX, y + 4, 20, 14, "TP",
                            isInside(mouseX, mouseY, tpX, y + 4, 20, 14), COL_EMERALD);
                    drawMiniAction(guiGraphics, visX, y + 4, 16, 14, wp.visible() ? "●" : "○",
                            isInside(mouseX, mouseY, visX, y + 4, 16, 14),
                            wp.visible() ? wp.color() : COL_TEXT_SECONDARY);
                    drawMiniAction(guiGraphics, delX, y + 4, 14, 14, "×",
                            isInside(mouseX, mouseY, delX, y + 4, 14, 14), COL_DEATH_ACCENT);
                } else {
                    int deathIdx = i - dimWaypoints.size();
                    DeathPoint dp = dimDeaths.get(deathIdx);
                    guiGraphics.fill(dx + 4, y + 3, dx + 6, y + rowH - 3, COL_DEATH_ACCENT);
                    drawScaledItem(guiGraphics, ICON_DEATH, dx + 9, y + 5, 0.75f);
                    String label = Component.translatable("screen.rustmap.death_point").getString()
                            + (deathIdx > 0 ? " #" + (deathIdx + 1) : "")
                            + " (" + dp.x() + ", " + dp.z() + ")";
                    if (this.font.width(label) > 116) {
                        label = this.font.plainSubstrByWidth(label, 110) + "..";
                    }
                    guiGraphics.text(this.font, label, dx + 26, y + 7, COL_TEXT_SECONDARY, true);

                    int dTpX = delX - 24;
                    drawMiniAction(guiGraphics, dTpX, y + 4, 20, 14, "TP",
                            isInside(mouseX, mouseY, dTpX, y + 4, 20, 14), COL_EMERALD);
                    drawMiniAction(guiGraphics, delX, y + 4, 14, 14, "×",
                            isInside(mouseX, mouseY, delX, y + 4, 14, 14), COL_DEATH_ACCENT);
                }
                y += rowH;
            }
            drawScrollbar(guiGraphics, dx, listTop, listBottom, totalRows, visibleRows, this.drawerScroll);
        }

        int addY = DRAWER_Y + drawerH - addBtnH - 6;
        boolean addHover = isInside(mouseX, mouseY, dx + 6, addY, DRAWER_W - 12, addBtnH);
        drawGlassBox(guiGraphics, dx + 6, addY, DRAWER_W - 12, addBtnH,
                addHover ? COL_EMERALD_HOVER : COL_EMERALD_DARK, COL_EMERALD);
        Component addLabel = Component.translatable("screen.rustmap.wp_add_here");
        guiGraphics.text(this.font, addLabel,
                dx + (DRAWER_W - this.font.width(addLabel)) / 2,
                addY + 6, COL_TEXT_PRIMARY, true);
    }

    private static void drawScrollbar(
            GuiGraphicsExtractor guiGraphics,
            int drawerX,
            int topY,
            int bottomY,
            int totalItems,
            int visibleRows,
            int scrollOffset
    ) {
        if (totalItems <= visibleRows || bottomY <= topY + 8) {
            return;
        }
        int trackX = drawerX + DRAWER_W - 5;
        int trackH = bottomY - topY - 4;
        guiGraphics.fill(trackX, topY + 2, trackX + 3, topY + 2 + trackH, COL_SWITCH_OFF);
        int thumbH = Math.max(16, (trackH * visibleRows) / totalItems);
        int maxScroll = Math.max(1, totalItems - visibleRows);
        int thumbY = topY + 2 + ((trackH - thumbH) * scrollOffset) / maxScroll;
        guiGraphics.fill(trackX, thumbY, trackX + 3, thumbY + thumbH, COL_EMERALD);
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
            int drawerX,
            int y,
            ItemStack icon,
            Component label,
            boolean enabled,
            int accent,
            int mouseX,
            int mouseY
    ) {
        boolean rowHover = isInside(mouseX, mouseY, drawerX + 4, y, DRAWER_W - 8, ROW_H);
        if (rowHover) {
            guiGraphics.fill(drawerX + 4, y, drawerX + DRAWER_W - 4, y + ROW_H, COL_BTN_HOVER);
        }
        if (enabled) {
            guiGraphics.fill(drawerX + 4, y + 4, drawerX + 6, y + ROW_H - 4, accent);
        }
        drawScaledItem(guiGraphics, icon, drawerX + 10, y + 4, 0.75f);
        guiGraphics.text(
                this.font,
                label,
                drawerX + 27,
                y + 6,
                enabled ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                true
        );
        drawPillSwitch(guiGraphics, drawerX + DRAWER_W - 28, y + 5, enabled);
    }

    private static void drawPillSwitch(GuiGraphicsExtractor guiGraphics, int x, int y, boolean on) {
        int track = on ? COL_SWITCH_ON : COL_SWITCH_OFF;
        int border = on ? COL_EMERALD : COL_BORDER;
        drawGlassBox(guiGraphics, x, y, 20, 10, track, border);
        int knobX = on ? (x + 11) : (x + 2);
        int knobColor = on ? COL_KNOB_ON : COL_KNOB_OFF;
        guiGraphics.fill(knobX, y + 2, knobX + 7, y + 8, knobColor);
    }

    private void renderWaypointDialog(GuiGraphicsExtractor guiGraphics, int mouseX, int mouseY) {
        guiGraphics.fill(0, 0, this.width, this.height, 0x8804060A);
        int x = (this.width - WP_DIALOG_W) / 2;
        int y = (this.height - WP_DIALOG_H) / 2;

        drawElevatedGlass(guiGraphics, x, y, WP_DIALOG_W, WP_DIALOG_H, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(x + 1, y + 1, x + WP_DIALOG_W - 1, y + 20, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + 20, x + WP_DIALOG_W - 1, y + 21, COL_BORDER);

        String title = Component.translatable("screen.rustmap.wp_dialog_title").getString()
                + "  (" + this.wpDialogX + ", " + this.wpDialogZ + ")";
        guiGraphics.text(this.font, title, x + 10, y + 6, COL_TEXT_PRIMARY, true);

        drawGlassBox(guiGraphics, x + 10, y + 27, WP_DIALOG_W - 20, 20, COL_INPUT_BG, COL_EMERALD);

        int colorY = y + 55;
        for (int i = 0; i < Waypoint.PRESET_COLORS.length; i++) {
            int cx = x + 12 + i * 27;
            boolean sel = this.wpDialogColorIdx == i;
            guiGraphics.fill(cx - 1, colorY - 1, cx + 19, colorY + 19,
                    sel ? COL_ACCENT : COL_BORDER);
            guiGraphics.fill(cx + 1, colorY + 1, cx + 17, colorY + 17, Waypoint.PRESET_COLORS[i]);
        }

        int iconY = y + 83;
        for (int i = 0; i < Waypoint.PRESET_ICON_COUNT; i++) {
            int ix = x + 12 + i * 27;
            boolean sel = this.wpDialogIconIdx == i;
            drawGlassBox(guiGraphics, ix - 1, iconY - 1, 20, 20,
                    sel ? COL_BTN_ACTIVE : COL_BTN_BG, sel ? COL_EMERALD : COL_BORDER);
            drawScaledItem(guiGraphics, Waypoint.presetIcon(i), ix + 3, iconY + 3, 0.75f);
        }

        int btnY = y + WP_DIALOG_H - 28;
        int btnW = (WP_DIALOG_W - 30) / 2;
        boolean saveHover = isInside(mouseX, mouseY, x + 10, btnY, btnW, 20);
        drawGlassBox(guiGraphics, x + 10, btnY, btnW, 20,
                saveHover ? COL_EMERALD_HOVER : COL_EMERALD_DARK, COL_EMERALD);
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

        drawElevatedGlass(guiGraphics, x, y, WARN_W, WARN_H, COL_PANEL_BG, COL_WARN_ACCENT);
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

    private void renderMarkerTooltip(
            GuiGraphicsExtractor guiGraphics,
            HoveredMarker marker,
            double refX,
            double refZ,
            int mouseX,
            int mouseY
    ) {
        int dist = (int) Math.round(Math.hypot(marker.x() - refX, marker.z() - refZ));
        String coords = marker.hasY()
                ? String.format(Locale.ROOT, "%d, %d, %d", marker.x(), marker.y(), marker.z())
                : String.format(Locale.ROOT, "%d, %d", marker.x(), marker.z());
        String text = String.format(Locale.ROOT, "%s  •  %s  •  %dm", marker.title(), coords, dist);
        int tw = this.font.width(text) + 16;
        int tx = Math.min(this.width - tw - 8, mouseX + 12);
        int ty = Math.max(TOP_BAR_Y + TOP_BAR_H + 6, mouseY - 22);
        drawElevatedGlass(guiGraphics, tx, ty, tw, 18, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(tx + 1, ty + 1, tx + 3, ty + 17, marker.accentColor());
        guiGraphics.text(this.font, text, tx + 8, ty + 5, COL_TEXT_PRIMARY, true);
    }

    private Component linkedDimensionMenuLabel() {
        String dim = viewedDimensionKey();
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

        drawElevatedGlass(guiGraphics, x, y, CTX_MENU_W, menuH, COL_PANEL_BG, COL_BORDER_ACTIVE);
        guiGraphics.fill(x + 1, y + 1, x + CTX_MENU_W - 1, y + CTX_HEADER_H, COL_PANEL_HEADER);
        guiGraphics.fill(x + 1, y + CTX_HEADER_H - 1, x + 36, y + CTX_HEADER_H, COL_EMERALD);
        guiGraphics.fill(x + 36, y + CTX_HEADER_H - 1, x + CTX_MENU_W - 1, y + CTX_HEADER_H, COL_BORDER);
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
                guiGraphics.fill(x + 2, iy + 3, x + 4, iy + CTX_ITEM_H - 3, COL_EMERALD);
            }
            guiGraphics.text(
                    this.font,
                    labels[i],
                    x + 9,
                    iy + 6,
                    hovered ? COL_TEXT_PRIMARY : COL_TEXT_SECONDARY,
                    true
            );
        }
    }

    private static void drawElevatedGlass(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            int bg,
            int border
    ) {
        guiGraphics.fill(x + 2, y + 2, x + w + 2, y + h + 2, COL_SHADOW);
        guiGraphics.fill(x, y, x + w, y + h, border);
        guiGraphics.fill(x + 1, y + 1, x + w - 1, y + h - 1, bg);
        guiGraphics.fill(x + 1, y + 1, x + w - 1, y + 2, COL_BEVEL_TOP);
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

    private static void drawHollowRect(
            GuiGraphicsExtractor guiGraphics,
            int x,
            int y,
            int w,
            int h,
            int color
    ) {
        guiGraphics.fill(x, y, x + w, y + 1, color);
        guiGraphics.fill(x, y + h - 1, x + w, y + h, color);
        guiGraphics.fill(x, y + 1, x + 1, y + h - 1, color);
        guiGraphics.fill(x + w - 1, y + 1, x + w, y + h - 1, color);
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
        if (mx < RULER_THICKNESS || my < RULER_THICKNESS) {
            return true;
        }
        if (this.ctxMenuOpen) {
            int menuH = CTX_HEADER_H + CTX_ITEM_H * CTX_ITEM_COUNT + 6;
            if (isInside(mx, my, this.ctxMenuX, this.ctxMenuY, CTX_MENU_W, menuH)) {
                return true;
            }
        }
        int topEnd = (this.coordXBox != null && this.coordXBox.isVisible())
                ? (this.centerBtnX + TOP_BAR_H)
                : (this.dimBarX + 22 * 3 + 4);
        if (isInside(mx, my, TOP_BAR_X, TOP_BAR_Y, topEnd - TOP_BAR_X, TOP_BAR_H)) {
            return true;
        }
        if (this.infoPillW > 0 && isInside(mx, my, this.infoPillX, TOP_BAR_Y, this.infoPillW, TOP_BAR_H)) {
            return true;
        }
        if (isInside(mx, my, RAIL_X, RAIL_Y, RAIL_BTN, 4 * RAIL_BTN + 3 * RAIL_GAP)) {
            return true;
        }
        if (this.drawerSlideAnim > 0.05f
                && isInside(mx, my, currentDrawerX(), DRAWER_Y, DRAWER_W, drawerHeight())) {
            return true;
        }
        int rx = rightDockX();
        int rightCount = (viewedDimensionId() == 0) ? 7 : 6;
        if (isInside(mx, my, rx, RAIL_Y, RIGHT_BTN, rightCount * RIGHT_BTN + (rightCount - 1) * RIGHT_GAP)) {
            return true;
        }
        if (isInside(mx, my, rx, this.height - 10 - RIGHT_BTN * 2 - 3, RIGHT_BTN, RIGHT_BTN * 2 + 3)) {
            return true;
        }
        if (isInside(mx, my, this.bottomDockX, this.bottomDockY, this.bottomDockW, BOTTOM_TILE + 6)) {
            return true;
        }
        return false;
    }

    private String playerDimensionKey() {
        if (this.minecraft == null || this.minecraft.level == null) {
            return "minecraft:overworld";
        }
        return this.minecraft.level.dimension().identifier().toString();
    }

    private int playerDimensionId() {
        return LoadedChunkExtractor.resolveDimensionId(this.bridge, playerDimensionKey());
    }

    private int viewedDimensionId() {
        return this.viewDimId >= 0 ? this.viewDimId : playerDimensionId();
    }

    private String viewedDimensionKey() {
        int vd = viewedDimensionId();
        return vd == playerDimensionId() ? playerDimensionKey() : dimensionKeyForId(vd);
    }

    private void switchPreviewDimension(int newDimId) {
        int oldDim = viewedDimensionId();
        if (newDimId == oldDim) {
            return;
        }
        double cx = this.camera.centerX();
        double cz = this.camera.centerZ();
        if (oldDim == 0 && newDimId == 1) {
            this.camera.centerOn(cx / 8.0, cz / 8.0);
        } else if (oldDim == 1 && newDimId == 0) {
            this.camera.centerOn(cx * 8.0, cz * 8.0);
        } else if (newDimId == 2) {
            this.camera.centerOn(0.0, 0.0);
        }
        this.viewDimId = newDimId;
        this.bottomDockScroll = 0;
        this.drawerScroll = 0;
        this.ctxMenuOpen = false;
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
                viewedDimensionKey(),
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
        triggerTargetPulse(created.x(), created.z(), viewedDimensionId(), created.color());
        showToast(created.name() + " (" + created.x() + ", " + created.z() + ")");
    }

    private boolean tryJumpFromTopCoordinateBoxes() {
        if (this.coordXBox == null || this.coordZBox == null) {
            return false;
        }
        String rx = this.coordXBox.getValue().trim();
        String rz = this.coordZBox.getValue().trim();
        if (rx.isEmpty() && rz.isEmpty()) {
            return false;
        }
        try {
            int tx = rx.isEmpty() ? (int) Math.round(this.camera.centerX()) : Integer.parseInt(rx);
            int tz = rz.isEmpty() ? (int) Math.round(this.camera.centerZ()) : Integer.parseInt(rz);
            if (Math.abs(tx) > 30_000_000 || Math.abs(tz) > 30_000_000) {
                return false;
            }
            this.camera.flyTo(tx, tz, 4.0);
            this.coordXBox.setFocused(false);
            this.coordZBox.setFocused(false);
            triggerTargetPulse(tx, tz, viewedDimensionId(), COL_EMERALD);
            showToast("X: " + tx + ", Z: " + tz);
            return true;
        } catch (NumberFormatException ignored) {
            return false;
        }
    }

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
            this.camera.flyTo(tx, tz, 4.0);
            this.searchBox.setFocused(false);
            triggerTargetPulse(tx, tz, viewedDimensionId(), COL_EMERALD);
            showToast("X: " + tx + ", Z: " + tz);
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
            this.pendingEnableKindAfterWarn = -1;
            this.structWarnOpen = true;
            syncEditBoxVisibility();
            return;
        }
        if (this.activeSeed.isEmpty()) {
            showToast(Component.translatable("screen.rustmap.no_seed_toast").getString());
            return;
        }
        int dimId = viewedDimensionId();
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
            this.camera.flyTo(pin.blockX(), pin.blockZ(), 4.0);
            triggerTargetPulse(pin.blockX(), pin.blockZ(), dimId, StructurePin.accentColor(pin.kind()));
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
        int dimId = viewedDimensionId();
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
            this.camera.flyTo(bx, bz, 6.0);
            triggerTargetPulse(bx, bz, dimId, biome.colorRgb());
            showToast(biome.displayName() + " (" + bx + ", " + bz + ")");
        } else {
            showToast(Component.translatable("screen.rustmap.biome_not_found").getString());
        }
    }

    private void centerOnPlayerAnimated(boolean resetZoom) {
        if (this.minecraft != null && this.minecraft.player != null) {
            LocalPlayer p = this.minecraft.player;
            this.viewDimId = playerDimensionId();
            if (resetZoom) {
                this.camera.centerOn(p.getX(), p.getZ());
                this.camera.resetZoom();
            } else {
                this.camera.flyTo(p.getX(), p.getZ(), this.camera.blocksPerPixel());
            }
            triggerTargetPulse((int) Math.floor(p.getX()), (int) Math.floor(p.getZ()),
                    this.viewDimId, COL_EMERALD);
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
            this.camera.flyTo(this.ctxWorldX, this.ctxWorldZ, this.camera.blocksPerPixel());
        } else if (idx == 4 && this.minecraft != null) {
            String dim = viewedDimensionKey();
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

    private boolean handleHudAndDocksClick(double mx, double my) {
        // 1. Top Command Bar: Seed pill, 3 Dimension tiles, Go! & Center buttons
        if (this.activeSeed.isPresent()
                && isInside(mx, my, this.seedPillX, TOP_BAR_Y, this.seedPillW, TOP_BAR_H)) {
            playClickSound();
            if (this.minecraft != null) {
                String seedStr = Long.toString(this.activeSeed.getAsLong());
                this.minecraft.keyboardHandler.setClipboard(seedStr);
                showToast(Component.translatable("screen.rustmap.seed_copied_toast", seedStr).getString());
            }
            return true;
        }

        for (int d = 0; d < 3; d++) {
            int dx = this.dimBarX + 2 + d * 22;
            if (isInside(mx, my, dx, TOP_BAR_Y + 2, 20, 18)) {
                playClickSound();
                switchPreviewDimension(d);
                return true;
            }
        }

        if (this.coordXBox != null && this.coordXBox.isVisible()) {
            if (isInside(mx, my, this.goBtnX, TOP_BAR_Y, this.goBtnW, TOP_BAR_H)) {
                playClickSound();
                tryJumpFromTopCoordinateBoxes();
                return true;
            }
            if (isInside(mx, my, this.centerBtnX, TOP_BAR_Y, TOP_BAR_H, TOP_BAR_H)) {
                playClickSound();
                centerOnPlayerAnimated(false);
                return true;
            }
        }

        // 2. Left Vertical Tool Rail
        for (int i = 0; i < 4; i++) {
            int by = RAIL_Y + i * (RAIL_BTN + RAIL_GAP);
            if (isInside(mx, my, RAIL_X, by, RAIL_BTN, RAIL_BTN)) {
                playClickSound();
                if (i == 3) {
                    if (this.minecraft != null) {
                        this.minecraft.gui.setScreen(
                                new RustMapConfigScreen(this, this.config, this::syncFromConfig));
                    }
                    return true;
                }
                if (this.drawerOpen && this.activeTab == i) {
                    this.drawerOpen = false;
                } else {
                    this.drawerOpen = true;
                    if (this.activeTab != i) {
                        this.activeTab = i;
                        this.drawerScroll = 0;
                        if (this.searchBox != null) {
                            this.searchBox.setValue("");
                        }
                    }
                }
                syncEditBoxVisibility();
                return true;
            }
        }

        // 3. Right Vertical Layer & Zoom Dock
        int rx = rightDockX();
        int ry = RAIL_Y;
        int dimId = viewedDimensionId();
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showTerrainView = !this.config.showTerrainView;
            this.config.save();
            return true;
        }
        ry += RIGHT_BTN + RIGHT_GAP;
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showRealChunks = !this.config.showRealChunks;
            this.config.save();
            return true;
        }
        ry += RIGHT_BTN + RIGHT_GAP;
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showChunkGrid = !this.config.showChunkGrid;
            this.config.save();
            return true;
        }
        ry += RIGHT_BTN + RIGHT_GAP;
        if (dimId == 0) {
            if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
                playClickSound();
                this.config.showSlimeChunks = !this.config.showSlimeChunks;
                this.config.save();
                return true;
            }
            ry += RIGHT_BTN + RIGHT_GAP;
        }
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showSpawn = !this.config.showSpawn;
            this.config.save();
            return true;
        }
        ry += RIGHT_BTN + RIGHT_GAP;
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showDeaths = !this.config.showDeaths;
            this.config.save();
            return true;
        }
        ry += RIGHT_BTN + RIGHT_GAP;
        if (isInside(mx, my, rx, ry, RIGHT_BTN, RIGHT_BTN)) {
            playClickSound();
            this.config.showDetails = !this.config.showDetails;
            this.config.save();
            return true;
        }

        int zoomInY = this.height - 10 - RIGHT_BTN * 2 - 3;
        int zoomOutY = this.height - 10 - RIGHT_BTN;
        if (zoomInY > ry + RIGHT_BTN + 8) {
            if (isInside(mx, my, rx, zoomInY, RIGHT_BTN, RIGHT_BTN)) {
                playClickSound();
                this.camera.zoomSmoothAt(1.3, this.width * 0.5, this.height * 0.5, this.width, this.height);
                return true;
            }
            if (isInside(mx, my, rx, zoomOutY, RIGHT_BTN, RIGHT_BTN)) {
                playClickSound();
                this.camera.zoomSmoothAt(-1.3, this.width * 0.5, this.height * 0.5, this.width, this.height);
                return true;
            }
        }

        // 4. Bottom Quick-Structure Dock
        if (handleBottomDockClick(mx, my, dimId)) {
            return true;
        }

        // 5. Slide-out Side Drawer
        if (!this.drawerOpen || this.drawerSlideAnim < 0.5f) {
            return false;
        }
        int dx = currentDrawerX();
        int drawerH = drawerHeight();
        if (!isInside(mx, my, dx, DRAWER_Y, DRAWER_W, drawerH)) {
            return false;
        }

        if (isInside(mx, my, dx + DRAWER_W - 18, DRAWER_Y + 2, 16, 16)) {
            playClickSound();
            this.drawerOpen = false;
            syncEditBoxVisibility();
            return true;
        }

        String dimKey = viewedDimensionKey();
        if (this.activeTab == TAB_STRUCTURES) {
            return handleStructuresTabClick(mx, my, dx, dimId, drawerH);
        }
        if (this.activeTab == TAB_BIOMES) {
            return handleBiomesTabClick(mx, my, dimId, drawerH);
        }
        return handleWaypointsTabClick(mx, my, dx, dimKey, drawerH);
    }

    private boolean handleBottomDockClick(double mx, double my, int dimId) {
        int dockH = BOTTOM_TILE + 6;
        if (!isInside(mx, my, this.bottomDockX, this.bottomDockY, this.bottomDockW, dockH)) {
            return false;
        }
        int[] kinds = StructurePin.kindsForDimension(dimId);
        int tileStartX = this.bottomDockX + 5;
        if (this.bottomDockHasPaging) {
            if (isInside(mx, my, this.bottomDockX + 2, this.bottomDockY + 2, 17, dockH - 4)) {
                playClickSound();
                this.bottomDockScroll = Math.max(0, this.bottomDockScroll - 3);
                return true;
            }
            int rightArrX = this.bottomDockX + this.bottomDockW - 19;
            if (isInside(mx, my, rightArrX, this.bottomDockY + 2, 17, dockH - 4)) {
                playClickSound();
                int maxScroll = Math.max(0, kinds.length - this.bottomDockVisibleCount);
                this.bottomDockScroll = Math.min(maxScroll, this.bottomDockScroll + 3);
                return true;
            }
            tileStartX = this.bottomDockX + 21;
        }

        int step = BOTTOM_TILE + BOTTOM_GAP;
        int end = Math.min(kinds.length, this.bottomDockScroll + this.bottomDockVisibleCount);
        for (int i = this.bottomDockScroll; i < end; i++) {
            int tx = tileStartX + (i - this.bottomDockScroll) * step;
            int ty = this.bottomDockY + 3;
            if (isInside(mx, my, tx, ty, BOTTOM_TILE, BOTTOM_TILE)) {
                playClickSound();
                int kind = kinds[i];
                if (!this.config.enableStructurePrediction) {
                    this.pendingEnableKindAfterWarn = kind;
                    this.structWarnOpen = true;
                    syncEditBoxVisibility();
                } else {
                    this.config.structureMask ^= StructurePin.bit(kind);
                    this.config.save();
                }
                return true;
            }
        }
        return true;
    }

    private boolean handleStructuresTabClick(double mx, double my, int dx, int dimId, int drawerH) {
        int topY = DRAWER_Y + DRAWER_HEADER_H + 6;
        int listBottom = DRAWER_Y + drawerH - 6;

        if (!this.config.enableStructurePrediction) {
            int cardH = Math.min(104, Math.max(70, listBottom - topY - 4));
            int enableY = topY + cardH - 24;
            if (isInside(mx, my, dx + 12, enableY, DRAWER_W - 24, 18)) {
                playClickSound();
                this.pendingEnableKindAfterWarn = -1;
                this.structWarnOpen = true;
                syncEditBoxVisibility();
                return true;
            }
            return true;
        }

        int findX = dx + DRAWER_W - 48;
        if (isInside(mx, my, findX, topY, 42, 18)) {
            playClickSound();
            jumpToNearestFilteredStructure();
            return true;
        }
        int btnY = topY + 22;
        int halfW = (DRAWER_W - 18) / 2;
        List<Integer> kinds = filteredStructureKinds(dimId);
        if (isInside(mx, my, dx + 6, btnY, halfW, 16)) {
            playClickSound();
            for (int kind : kinds) {
                this.config.structureMask |= StructurePin.bit(kind);
            }
            this.config.save();
            return true;
        }
        int noneX = dx + 12 + halfW;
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
        return true;
    }

    private boolean handleBiomesTabClick(double mx, double my, int dimId, int drawerH) {
        int listTop = DRAWER_Y + DRAWER_HEADER_H + 30;
        int listBottom = DRAWER_Y + drawerH - 6;
        if (my < listTop || my >= listBottom) {
            return true;
        }
        List<BiomeCatalog.Entry> biomes = filteredBiomes(dimId);
        int idx = this.drawerScroll + (int) ((my - listTop) / ROW_H);
        if (idx >= 0 && idx < biomes.size()) {
            playClickSound();
            jumpToNearestBiome(biomes.get(idx));
            return true;
        }
        return true;
    }

    private boolean handleWaypointsTabClick(double mx, double my, int dx, String dimKey, int drawerH) {
        int addBtnH = 20;
        int addY = DRAWER_Y + drawerH - addBtnH - 6;
        if (isInside(mx, my, dx + 6, addY, DRAWER_W - 12, addBtnH)) {
            playClickSound();
            int px = (viewedDimensionId() == playerDimensionId()
                    && this.minecraft != null && this.minecraft.player != null)
                    ? (int) Math.floor(this.minecraft.player.getX())
                    : (int) Math.floor(this.camera.centerX());
            int pz = (viewedDimensionId() == playerDimensionId()
                    && this.minecraft != null && this.minecraft.player != null)
                    ? (int) Math.floor(this.minecraft.player.getZ())
                    : (int) Math.floor(this.camera.centerZ());
            openWaypointDialog(px, pz);
            return true;
        }

        int listTop = DRAWER_Y + DRAWER_HEADER_H + 6;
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

        int delX = dx + DRAWER_W - 22;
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
                this.camera.flyTo(wp.x(), wp.z(), 4.0);
                triggerTargetPulse(wp.x(), wp.z(), viewedDimensionId(), wp.color());
            }
        } else {
            DeathPoint dp = dimDeaths.get(idx - dimWaypoints.size());
            int dTpX = delX - 24;
            if (mx >= delX) {
                this.onDeleteDeath.accept(dp);
            } else if (mx >= dTpX) {
                teleportTo(dp.x(), dp.z());
            } else {
                this.camera.flyTo(dp.x(), dp.z(), 4.0);
                triggerTargetPulse(dp.x(), dp.z(), viewedDimensionId(), COL_DEATH_ACCENT);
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
                    if (this.pendingEnableKindAfterWarn >= 0) {
                        this.config.structureMask |= StructurePin.bit(this.pendingEnableKindAfterWarn);
                    }
                    this.pendingEnableKindAfterWarn = -1;
                    this.config.save();
                    this.structWarnOpen = false;
                    syncFromConfig();
                    return true;
                }
                if (isInside(mx, my, x + 20 + btnW, btnY, btnW, 20)
                        || !isInside(mx, my, x, y, WARN_W, WARN_H)) {
                    playClickSound();
                    this.pendingEnableKindAfterWarn = -1;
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
            // Check EditBox clicks first so clicking X / Z / Search focuses cleanly
            if (super.mouseClicked(event, isDoubleClick)) {
                return true;
            }
            if (handleHudAndDocksClick(event.x(), event.y())) {
                return true;
            }
            clearInputFocus();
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

    private void clearInputFocus() {
        if (this.searchBox != null) {
            this.searchBox.setFocused(false);
        }
        if (this.coordXBox != null) {
            this.coordXBox.setFocused(false);
        }
        if (this.coordZBox != null) {
            this.coordZBox.setFocused(false);
        }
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
                this.ctxMenuX = Math.max(RULER_THICKNESS + 4,
                        Math.min(this.width - CTX_MENU_W - 6, (int) event.x()));
                this.ctxMenuY = Math.max(TOP_BAR_Y + TOP_BAR_H + 4,
                        Math.min(this.height - menuH - 6, (int) event.y()));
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
        if (this.drawerOpen
                && this.drawerSlideAnim > 0.5f
                && isInside(mouseX, mouseY, currentDrawerX(), DRAWER_Y, DRAWER_W, drawerHeight())) {
            this.drawerScroll = Math.max(0, this.drawerScroll - (int) Math.signum(scrollY));
            return true;
        }
        if (this.bottomDockHasPaging
                && isInside(mouseX, mouseY, this.bottomDockX, this.bottomDockY,
                        this.bottomDockW, BOTTOM_TILE + 6)) {
            int[] kinds = StructurePin.kindsForDimension(viewedDimensionId());
            int maxScroll = Math.max(0, kinds.length - this.bottomDockVisibleCount);
            this.bottomDockScroll = Math.max(0, Math.min(maxScroll,
                    this.bottomDockScroll - (int) Math.signum(scrollY) * 2));
            return true;
        }
        if (scrollY != 0.0) {
            this.ctxMenuOpen = false;
            this.camera.zoomSmoothAt(scrollY, mouseX, mouseY, this.width, this.height);
            return true;
        }
        return super.mouseScrolled(mouseX, mouseY, scrollX, scrollY);
    }

    @Override
    public boolean keyPressed(KeyEvent event) {
        int key = event.key();
        if (this.structWarnOpen) {
            if (key == InputConstants.KEY_ESCAPE) {
                this.pendingEnableKindAfterWarn = -1;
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

        if ((this.coordXBox != null && this.coordXBox.isFocused())
                || (this.coordZBox != null && this.coordZBox.isFocused())) {
            if (key == InputConstants.KEY_RETURN || key == InputConstants.KEY_NUMPADENTER) {
                playClickSound();
                tryJumpFromTopCoordinateBoxes();
                return true;
            }
            if (key == InputConstants.KEY_ESCAPE) {
                clearInputFocus();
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
                    List<BiomeCatalog.Entry> matched = filteredBiomes(viewedDimensionId());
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
        if (key == InputConstants.KEY_T) {
            playClickSound();
            this.config.showTerrainView = !this.config.showTerrainView;
            this.config.save();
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
            playClickSound();
            centerOnPlayerAnimated(key == InputConstants.KEY_R);
            return true;
        }
        return super.keyPressed(event);
    }
}
