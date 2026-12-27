package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap3d.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap3d.client.render.Map2dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.Map3dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.MapCamera;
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
 * Client entrypoint for RustMap3D (Minecraft 26.4.1 / Fabric / RenderPearl Vulkan+OpenGL).
 *
 * <p>Manages the native FFM lifecycle, hooks {@link ClientChunkEvents} into the tick-budgeted
 * {@link LoadedChunkExtractor}, auto-detects singleplayer world seeds for large-radius speculative
 * terrain generation, opens the fullscreen 2D/3D {@link WorldMap3dScreen} on {@code M}, and
 * guarantees complete GPU + native memory cleanup on world disconnect and client shutdown.
 */
@Environment(EnvType.CLIENT)
public final class RustMap3dClient implements ClientModInitializer {
    public static final String MOD_ID = "rustmap3d";
    private static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);
    private static final int DEFAULT_SPECULATIVE_RADIUS = 64;
    private static final int BACKGROUND_SPECULATIVE_BUDGET = 32;

    private final LoadedChunkExtractor chunkExtractor = new LoadedChunkExtractor();
    private final MapCamera mapCamera = new MapCamera();
    private final Map2dRenderer map2dRenderer = new Map2dRenderer();
    private final Map3dRenderer map3dRenderer = new Map3dRenderer();

    private KeyMapping openMapKey;
    private NativeBridge bridge;
    private String disabledReason;

    private boolean mode2d = true;
    private int speculativeRadius = DEFAULT_SPECULATIVE_RADIUS;
    private OptionalLong activeSeed = OptionalLong.empty();
    private boolean seedSyncedForCurrentWorld;

    @Override
    public void onInitializeClient() {
        KeyMapping.Category mapCategory = KeyMapping.Category.register(
                Identifier.fromNamespaceAndPath(MOD_ID, "main")
        );
        this.openMapKey = KeyMappingHelper.registerKeyMapping(new KeyMapping(
                "key.rustmap3d.open_map",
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
            this.bridge.setSpeculativeRadius(this.speculativeRadius);
            LOGGER.info(
                    "Loaded RustMap3D native core (ABI v{}, live objects={})",
                    this.bridge.abiVersion(),
                    this.bridge.liveObjects()
            );
        } catch (NativeBridgeException e) {
            this.disabledReason = e.getMessage();
            LOGGER.error("Failed to initialize RustMap3D native core", e);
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
                if (this.activeSeed.isPresent() && !(client.gui.screen() instanceof WorldMap3dScreen)) {
                    int dimId = LoadedChunkExtractor.resolveDimensionId(
                            this.bridge, level.dimension().identifier().toString());
                    this.bridge.updateSpeculative(
                            dimId, playerChunkX, playerChunkZ, BACKGROUND_SPECULATIVE_BUDGET);
                }
            } catch (NativeBridgeException e) {
                LOGGER.warn("Background map tick failed", e);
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
            this.bridge.setSpeculativeRadius(this.speculativeRadius);
            LOGGER.info("Detected singleplayer world seed {} (speculative radius={} chunks)",
                    seed, this.speculativeRadius);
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
                            "message.rustmap3d.native_unavailable",
                            this.disabledReason != null ? this.disabledReason : "unknown error"
                    )
            );
            return;
        }

        if (client.gui.screen() instanceof WorldMap3dScreen) {
            client.gui.setScreen(null);
            return;
        }

        syncSingleplayerSeedIfNeeded(client);
        this.mapCamera.centerOn(player.getX(), player.getY(), player.getZ());
        client.gui.setScreen(new WorldMap3dScreen(
                this.bridge,
                this.map2dRenderer,
                this.map3dRenderer,
                this.mapCamera,
                this.chunkExtractor,
                this.openMapKey,
                this.mode2d,
                this.speculativeRadius,
                this.activeSeed,
                m -> this.mode2d = m,
                r -> this.speculativeRadius = r,
                s -> this.activeSeed = s
        ));
    }

    private void resetWorldState() {
        this.chunkExtractor.reset();
        this.map3dRenderer.releaseWorldVram();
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
        this.map3dRenderer.close();
        if (this.bridge != null) {
            try {
                this.bridge.close();
                LOGGER.info("Closed RustMap3D native core cleanly.");
            } finally {
                this.bridge = null;
            }
        }
    }
}
