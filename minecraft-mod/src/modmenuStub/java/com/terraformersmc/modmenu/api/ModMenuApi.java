package com.terraformersmc.modmenu.api;

/** Compile-only stub for optional Mod Menu entrypoint integration (not packaged in JAR). */
public interface ModMenuApi {
    default ConfigScreenFactory<?> getModConfigScreenFactory() {
        return screen -> null;
    }
}
