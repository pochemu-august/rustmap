package io.github.pochemuaugust.rustmap.client;

import com.terraformersmc.modmenu.api.ConfigScreenFactory;
import com.terraformersmc.modmenu.api.ModMenuApi;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;

/**
 * Optional Mod Menu entrypoint exposing {@link RustMapConfigScreen} in the Mods list.
 */
@Environment(EnvType.CLIENT)
public final class RustMapModMenuIntegration implements ModMenuApi {
    @Override
    public ConfigScreenFactory<?> getModConfigScreenFactory() {
        return parent -> new RustMapConfigScreen(parent, RustMapClient.config(), null);
    }
}
