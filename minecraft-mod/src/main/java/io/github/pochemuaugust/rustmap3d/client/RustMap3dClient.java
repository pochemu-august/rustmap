package io.github.pochemuaugust.rustmap3d.client;

import com.mojang.blaze3d.platform.InputConstants;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridgeException;
import io.github.pochemuaugust.rustmap3d.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap3d.bridge.PlayerInfo;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keybinding.v1.KeyBindingHelper;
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
 * <p>In Phase 0, pressing {@code M} validates the end-to-end Java ↔ Rust FFM pipeline in-game by
 * sending the player's live coordinates, rotation and dimension to {@code map-ffi} and displaying
 * the native response. If the game is launched on Java 21 (without the finalized FFM API), the mod
 * degrades cleanly and informs the player.
 */
@Environment(EnvType.CLIENT)
public final class RustMap3dClient implements ClientModInitializer {
    public static final String MOD_ID = "rustmap3d";
    private static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);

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

        ClientTickEvents.END_CLIENT_TICK.register(this::onEndClientTick);
        ClientLifecycleEvents.CLIENT_STOPPING.register(client -> shutdownNativeBridge());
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

        String dimKey = level.dimension().location().toString();
        int dimId = this.bridge.dimensionFromKey(dimKey);
        if (dimId < 0) {
            // Custom modded dimensions default to Overworld rules until custom dimension profiles exist.
            dimId = 0;
        }

        try {
            PlayerInfo info = this.bridge.updatePlayer(
                    player.getX(),
                    player.getY(),
                    player.getZ(),
                    player.getYRot(),
                    player.getXRot(),
                    dimId
            );
            String summary = this.bridge.describeContext().orElseGet(info::toString);
            player.displayClientMessage(
                    Component.translatable("message.rustmap3d.sync_status", summary),
                    true
            );
        } catch (NativeBridgeException e) {
            LOGGER.warn("Native player update failed", e);
            player.displayClientMessage(
                    Component.translatable("message.rustmap3d.native_unavailable", e.getMessage()),
                    false
            );
        }
    }

    private void shutdownNativeBridge() {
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
