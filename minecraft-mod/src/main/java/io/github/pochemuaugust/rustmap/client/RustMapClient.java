package io.github.pochemuaugust.rustmap.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap.client.render.Map2dCamera;
import io.github.pochemuaugust.rustmap.client.render.Map2dRenderer;
import java.util.OptionalLong;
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
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Client entrypoint for the RustMap 2D Seed Atlas (Minecraft 26.4.1 / Fabric / Vulkan &amp; OpenGL).
 */
@Environment(EnvType.CLIENT)
public final class RustMapClient implements ClientModInitializer {
    public static final String MOD_ID = "rustmap";
    private static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);

    private final LoadedChunkExtractor chunkExtractor = new LoadedChunkExtractor();
    private final Map2dCamera mapCamera = new Map2dCamera();
    private final Map2dRenderer map2dRenderer = new Map2dRenderer();

    private KeyMapping openMapKey;
    private NativeBridge bridge;
    private String disabledReason;

    private boolean showRealChunks = true;
    private boolean showStructures = true;
    private boolean showDetails = false;
    private OptionalLong activeSeed = OptionalLong.empty();
    private boolean seedSyncedForCurrentWorld;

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
                    "Loaded RustMap 2D Atlas native core (ABI v{}, live objects={})",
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
            syncSingleplayerSeedIfNeeded(client);

            int playerChunkX = ((int) Math.floor(player.getX())) >> 4;
            int playerChunkZ = ((int) Math.floor(player.getZ())) >> 4;
            try {
                this.chunkExtractor.tick(client, level, this.bridge, playerChunkX, playerChunkZ);
            } catch (NativeBridgeException e) {
                LOGGER.warn("Background chunk extraction tick failed", e);
            }
        }

        while (this.openMapKey.consumeClick()) {
            handleMapKeyPress(client);
        }
    }

    private void syncSingleplayerSeedIfNeeded(Minecraft client) {
        if (this.seedSyncedForCurrentWorld) {
            return;
        }
        this.seedSyncedForCurrentWorld = true;
        IntegratedServer server = client.getSingleplayerServer();
        if (server != null) {
            long seed = server.overworld().getSeed();
            this.activeSeed = OptionalLong.of(seed);
            this.bridge.setWorldSeed(true, seed);
            LOGGER.info("Detected singleplayer world seed {} for infinite 2D biome atlas", seed);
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

        syncSingleplayerSeedIfNeeded(client);
        this.mapCamera.centerOn(player.getX(), player.getZ());
        client.gui.setScreen(new WorldMapScreen(
                this.bridge,
                this.map2dRenderer,
                this.mapCamera,
                this.chunkExtractor,
                this.openMapKey,
                this.showRealChunks,
                this.showStructures,
                this.showDetails,
                this.activeSeed,
                v -> this.showRealChunks = v,
                v -> this.showStructures = v,
                v -> this.showDetails = v,
                s -> this.activeSeed = s
        ));
    }

    private void resetWorldState() {
        this.chunkExtractor.reset();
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
