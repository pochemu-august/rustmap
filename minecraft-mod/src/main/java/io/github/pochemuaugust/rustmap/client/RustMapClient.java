package io.github.pochemuaugust.rustmap.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap.bridge.StructurePin;
import io.github.pochemuaugust.rustmap.client.render.Map2dCamera;
import io.github.pochemuaugust.rustmap.client.render.Map2dRenderer;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.Set;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientChunkEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keymapping.v1.KeyMappingHelper;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.server.IntegratedServer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.GlobalPos;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Client entrypoint for RustMap (Minecraft 26.4.1 / Fabric / Vulkan &amp; OpenGL).
 */
@Environment(EnvType.CLIENT)
public final class RustMapClient implements ClientModInitializer {
    public static final String MOD_ID = "rustmap";
    private static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);
    private static final int MAX_RECORDED_DEATHS = 12;

    /** Recorded player death waypoint. */
    public record DeathPoint(String dimensionKey, int x, int y, int z) {
    }

    private final LoadedChunkExtractor chunkExtractor = new LoadedChunkExtractor();
    private final WorldMapDiskStorage diskStorage = new WorldMapDiskStorage();
    private final Map2dCamera mapCamera = new Map2dCamera();
    private final Map2dRenderer map2dRenderer = new Map2dRenderer();
    private final List<DeathPoint> deathPoints = new ArrayList<>();
    private final Set<String> dismissedDeathKeys = new HashSet<>();
    private final List<Waypoint> waypoints = new ArrayList<>();

    private KeyMapping openMapKey;
    private NativeBridge bridge;
    private String disabledReason;

    private boolean showRealChunks = true;
    private boolean showChunkGrid = false;
    private boolean showSlimeChunks = false;
    private int structureMask = StructurePin.ALL_MASK;
    private boolean showSpawn = true;
    private boolean showDeaths = true;
    private boolean showDetails = false;
    private OptionalLong activeSeed = OptionalLong.empty();
    private boolean seedSyncedForCurrentWorld;
    private boolean wasPlayerAlive = true;

    @Override
    public void onInitializeClient() {
        KeyMapping.Category mapCategory = KeyMapping.Category.register(
                Identifier.fromNamespaceAndPath(MOD_ID, "main")
        );
        this.openMapKey = KeyMappingHelper.registerKeyMapping(new KeyMapping(
                "key.rustmap.open_map",
                InputConstants.KEY_M,
                mapCategory
        ));

        initNativeBridge();

        ClientChunkEvents.CHUNK_LOAD.register((world, chunk) -> {
            if (this.bridge != null) {
                this.chunkExtractor.onChunkLoad(world, chunk);
            }
        });
        ClientChunkEvents.CHUNK_UNLOAD.register((world, chunk) -> {
            if (this.bridge != null) {
                this.chunkExtractor.onChunkUnload(world, chunk);
            }
        });

        ClientTickEvents.END_CLIENT_TICK.register(this::onEndClientTick);
        ClientPlayConnectionEvents.DISCONNECT.register((handler, client) -> resetWorldState());
        ClientLifecycleEvents.CLIENT_STOPPING.register(client -> shutdownAll());
    }

    private void initNativeBridge() {
        try {
            this.bridge = NativeLibraryLoader.loadBundled();
            LOGGER.info(
                    "Loaded RustMap native core (ABI v{}, live objects={})",
                    this.bridge.abiVersion(),
                    this.bridge.liveObjects()
            );
        } catch (NativeBridgeException e) {
            this.disabledReason = e.getMessage();
            LOGGER.error("Failed to initialize RustMap native core", e);
        }
    }

    private void onEndClientTick(Minecraft client) {
        LocalPlayer player = client.player;
        ClientLevel level = client.level;
        if (player != null && level != null && this.bridge != null) {
            syncWorldSessionIfNeeded(client);
            trackPlayerDeaths(player, level);

            boolean mapOpen = client.gui.screen() instanceof WorldMapScreen;
            // Feed restored chunks from disk faster when map is open.
            List<byte[]> restored = this.diskStorage.drainLoadedChunks(mapOpen ? 48 : 16);
            for (byte[] chunkBatch : restored) {
                try {
                    this.bridge.ingestChunks(chunkBatch);
                } catch (NativeBridgeException e) {
                    LOGGER.debug("Skipping incompatible cached chunk batch", e);
                }
            }

            int playerChunkX = ((int) Math.floor(player.getX())) >> 4;
            int playerChunkZ = ((int) Math.floor(player.getZ())) >> 4;
            try {
                this.chunkExtractor.tick(
                        client,
                        level,
                        this.bridge,
                        this.diskStorage,
                        playerChunkX,
                        playerChunkZ,
                        mapOpen ? 16 : LoadedChunkExtractor.MAX_CHUNKS_PER_TICK
                );
            } catch (NativeBridgeException e) {
                LOGGER.warn("Background chunk extraction tick failed", e);
            }
            this.diskStorage.tickFlushIfDue();
        }

        while (this.openMapKey.consumeClick()) {
            handleMapKeyPress(client);
        }
    }

    private void trackPlayerDeaths(LocalPlayer player, ClientLevel level) {
        boolean alive = player.isAlive();
        if (this.wasPlayerAlive && !alive) {
            recordDeath(
                    level.dimension().identifier().toString(),
                    (int) Math.floor(player.getX()),
                    (int) Math.floor(player.getY()),
                    (int) Math.floor(player.getZ())
            );
        }
        this.wasPlayerAlive = alive;

        // Also sync vanilla's persisted last death location (recovery compass target).
        Optional<GlobalPos> lastDeath = player.getLastDeathLocation();
        if (lastDeath.isPresent()) {
            GlobalPos gp = lastDeath.get();
            BlockPos pos = gp.pos();
            String dim = gp.dimension().identifier().toString();
            String key = deathKey(dim, pos.getX(), pos.getZ());
            if (!this.dismissedDeathKeys.contains(key)) {
                recordDeath(dim, pos.getX(), pos.getY(), pos.getZ());
            }
        }
    }

    static String deathKey(String dimKey, int x, int z) {
        return dimKey + ":" + (x >> 2) + ":" + (z >> 2);
    }

    private void recordDeath(String dimKey, int x, int y, int z) {
        for (DeathPoint existing : this.deathPoints) {
            if (existing.dimensionKey().equals(dimKey)
                    && Math.abs(existing.x() - x) <= 2
                    && Math.abs(existing.z() - z) <= 2) {
                return;
            }
        }
        this.deathPoints.add(0, new DeathPoint(dimKey, x, y, z));
        while (this.deathPoints.size() > MAX_RECORDED_DEATHS) {
            this.deathPoints.remove(this.deathPoints.size() - 1);
        }
        this.diskStorage.saveDeaths(this.deathPoints);
    }

    private void syncWorldSessionIfNeeded(Minecraft client) {
        if (this.seedSyncedForCurrentWorld) {
            return;
        }
        this.seedSyncedForCurrentWorld = true;

        String worldId;
        IntegratedServer server = client.getSingleplayerServer();
        if (server != null) {
            long seed = server.overworld().getSeed();
            this.activeSeed = OptionalLong.of(seed);
            this.bridge.setWorldSeed(true, seed);
            worldId = "sp_" + server.getWorldData().getLevelName() + "_" + Long.toUnsignedString(seed, 36);
            LOGGER.info("Detected singleplayer world seed {} (cache id={})", seed, worldId);
        } else if (client.getCurrentServer() != null) {
            worldId = "mp_" + client.getCurrentServer().ip;
        } else {
            worldId = "default";
        }

        WorldMapDiskStorage.WorldSessionData session =
                this.diskStorage.openWorld(client.gameDirectory.toPath(), worldId);
        for (int i = session.deaths().size() - 1; i >= 0; i--) {
            DeathPoint dp = session.deaths().get(i);
            recordDeathWithoutSave(dp.dimensionKey(), dp.x(), dp.y(), dp.z());
        }
        this.waypoints.clear();
        this.waypoints.addAll(session.waypoints());
    }

    private void recordDeathWithoutSave(String dimKey, int x, int y, int z) {
        for (DeathPoint existing : this.deathPoints) {
            if (existing.dimensionKey().equals(dimKey)
                    && Math.abs(existing.x() - x) <= 2
                    && Math.abs(existing.z() - z) <= 2) {
                return;
            }
        }
        this.deathPoints.add(0, new DeathPoint(dimKey, x, y, z));
        while (this.deathPoints.size() > MAX_RECORDED_DEATHS) {
            this.deathPoints.remove(this.deathPoints.size() - 1);
        }
    }

    private void handleMapKeyPress(Minecraft client) {
        LocalPlayer player = client.player;
        ClientLevel level = client.level;
        if (player == null || level == null) {
            return;
        }
        if (this.bridge == null) {
            player.sendSystemMessage(
                    Component.translatable(
                            "message.rustmap.native_unavailable",
                            this.disabledReason != null ? this.disabledReason : "unknown error"
                    )
            );
            return;
        }

        if (client.gui.screen() instanceof WorldMapScreen) {
            client.gui.setScreen(null);
            return;
        }

        syncWorldSessionIfNeeded(client);
        this.mapCamera.centerOn(player.getX(), player.getZ());
        client.gui.setScreen(new WorldMapScreen(
                this.bridge,
                this.map2dRenderer,
                this.mapCamera,
                this.chunkExtractor,
                this.openMapKey,
                this.showRealChunks,
                this.showChunkGrid,
                this.showSlimeChunks,
                this.structureMask,
                this.showSpawn,
                this.showDeaths,
                this.showDetails,
                this.activeSeed,
                this.deathPoints,
                this.waypoints,
                v -> this.showRealChunks = v,
                v -> this.showChunkGrid = v,
                v -> this.showSlimeChunks = v,
                m -> this.structureMask = m,
                v -> this.showSpawn = v,
                v -> this.showDeaths = v,
                v -> this.showDetails = v,
                () -> this.diskStorage.saveWaypoints(this.waypoints),
                deleted -> {
                    this.dismissedDeathKeys.add(deathKey(deleted.dimensionKey(), deleted.x(), deleted.z()));
                    this.deathPoints.remove(deleted);
                    this.diskStorage.saveDeaths(this.deathPoints);
                }
        ));
    }

    private void resetWorldState() {
        this.diskStorage.flushAndCloseWorld();
        this.chunkExtractor.reset();
        this.deathPoints.clear();
        this.dismissedDeathKeys.clear();
        this.waypoints.clear();
        this.wasPlayerAlive = true;
        this.seedSyncedForCurrentWorld = false;
        this.activeSeed = OptionalLong.empty();
        if (this.bridge != null) {
            try {
                this.bridge.clearCache();
                this.bridge.setWorldSeed(false, 0L);
            } catch (NativeBridgeException e) {
                LOGGER.warn("Failed to clear native world cache on disconnect", e);
            }
        }
    }

    private void shutdownAll() {
        this.diskStorage.shutdown();
        this.chunkExtractor.reset();
        this.map2dRenderer.close();
        if (this.bridge != null) {
            try {
                this.bridge.close();
                LOGGER.info("Closed RustMap native core cleanly.");
            } finally {
                this.bridge = null;
            }
        }
    }
}
