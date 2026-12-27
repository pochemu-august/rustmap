package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap3d.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap3d.client.render.Map3dRenderer;
import io.github.pochemuaugust.rustmap3d.client.render.MapCamera;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientChunkEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keybinding.v1.KeyBindingHelper;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import org.lwjgl.glfw.GLFW;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Client entrypoint for RustMap3D.
 *
 * <p>Manages the native FFM lifecycle, hooks {@link ClientChunkEvents} into the tick-budgeted
 * {@link LoadedChunkExtractor}, opens the fullscreen OpenGL {@link WorldMap3dScreen} on {@code M},
 * and guarantees complete VRAM + native memory cleanup on world disconnect and client shutdown.
 */
@Environment(EnvType.CLIENT)
public final class RustMap3dClient implements ClientModInitializer {
    public static final String MOD_ID = "rustmap3d";
    private static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);

    private final LoadedChunkExtractor chunkExtractor = new LoadedChunkExtractor();
    private final MapCamera mapCamera = new MapCamera();
    private final Map3dRenderer mapRenderer = new Map3dRenderer();

    private KeyMapping openMapKey;
    private NativeBridge bridge;
    private String disabledReason;

    @Override
    public void onInitializeClient() {
        this.openMapKey = KeyBindingHelper.registerKeyBinding(new KeyMapping(
                "key.rustmap3d.open_map",
                InputConstants.Type.KEYSYM,
                GLFW.GLFW_KEY_M,
                "category.rustmap3d.main"
        ));

        initNativeBridge();

        ClientChunkEvents.CHUNK_LOAD.register((world, chunk) -> {
            if (this.bridge != null) {
                this.chunkExtractor.onChunkLoad(world, chunk);
            }
        });
        ClientChunkEvents.CHUNK_UNLOAD.register((world, chunk) -> {
            if (this.bridge != null) {
                try {
                    this.chunkExtractor.onChunkUnload(world, chunk, this.bridge);
                } catch (NativeBridgeException e) {
                    LOGGER.warn("Failed to remove unloaded chunk from native cache", e);
                }
            }
        });

        ClientTickEvents.END_CLIENT_TICK.register(this::onEndClientTick);
        ClientPlayConnectionEvents.DISCONNECT.register((handler, client) -> resetWorldState());
        ClientLifecycleEvents.CLIENT_STOPPING.register(client -> shutdownAll());
    }

    private void initNativeBridge() {
        if (!NativeLibraryLoader.isFfmRuntimeSupported()) {
            int feature = Runtime.version().feature();
            this.disabledReason = "Java " + feature;
            LOGGER.warn(
                    "RustMap3D native FFM bridge requires Java 22+, but Minecraft is running on Java {}. "
                            + "3D map functionality is disabled.",
                    feature
            );
            return;
        }
        try {
            this.bridge = NativeLibraryLoader.loadBundled();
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

    private void handleMapKeyPress(Minecraft client) {
        LocalPlayer player = client.player;
        ClientLevel level = client.level;
        if (player == null || level == null) {
            return;
        }
        if (this.bridge == null) {
            if (!NativeLibraryLoader.isFfmRuntimeSupported()) {
                player.displayClientMessage(
                        Component.translatable(
                                "message.rustmap3d.java22_required",
                                Integer.toString(Runtime.version().feature())
                        ),
                        false
                );
            } else {
                player.displayClientMessage(
                        Component.translatable(
                                "message.rustmap3d.native_unavailable",
                                this.disabledReason != null ? this.disabledReason : "unknown error"
                        ),
                        false
                );
            }
            return;
        }

        if (client.screen instanceof WorldMap3dScreen) {
            client.setScreen(null);
            return;
        }

        this.mapCamera.centerOn(player.getX(), player.getY(), player.getZ());
        client.setScreen(new WorldMap3dScreen(
                this.bridge,
                this.mapRenderer,
                this.mapCamera,
                this.chunkExtractor,
                this.openMapKey
        ));
    }

    private void resetWorldState() {
        this.chunkExtractor.reset();
        this.mapRenderer.releaseWorldVram();
        if (this.bridge != null) {
            try {
                this.bridge.clearCache();
            } catch (NativeBridgeException e) {
                LOGGER.warn("Failed to clear native world cache on disconnect", e);
            }
        }
    }

    private void shutdownAll() {
        this.chunkExtractor.reset();
        this.mapRenderer.close();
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
