package io.github.pochemuaugust.rustmap.client;

import io.github.pochemuaugust.rustmap.bridge.StructurePin;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Properties;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Persistent client configuration for RustMap saved to {@code <gameDir>/config/rustmap.properties}.
 *
 * <p>Structure prediction is disabled by default so the atlas acts as a pure, accurate biome &amp;
 * explored-chunk world map until the user explicitly opts in after reading the accuracy notice.
 */
@Environment(EnvType.CLIENT)
public final class RustMapConfig {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);

    public static final int[] RADIUS_OPTIONS = {16_000, 32_000, 48_000, 64_000};
    public static final int[] MAX_PINS_OPTIONS = {128, 256, 320, 512};
    public static final int[] CHUNK_BUDGET_OPTIONS = {4, 8, 16};

    private Path configFile;

    // Structure prediction (OFF by default!)
    public boolean enableStructurePrediction = false;
    public boolean structureDisclaimerAccepted = false;
    public int structureSearchRadius = 48_000;
    public int maxStructurePins = 320;
    public int structureMask = StructurePin.DEFAULT_MASK;

    // Map layers & markers
    public boolean showTerrainView = true;
    public boolean showRealChunks = true;
    public boolean showChunkGrid = false;
    public boolean showSlimeChunks = false;
    public boolean showSpawn = true;
    public boolean showDeaths = true;
    public boolean showDetails = false;

    // Persistence, UX & performance
    public boolean enableDiskCache = true;
    public boolean enableUiSounds = true;
    public int chunkExtractionBudget = 8;

    public void load(Path gameDir) {
        this.configFile = gameDir.resolve("config").resolve("rustmap.properties");
        if (!Files.exists(this.configFile)) {
            save();
            return;
        }
        Properties props = new Properties();
        try (InputStream in = Files.newInputStream(this.configFile)) {
            props.load(in);
        } catch (IOException e) {
            LOGGER.warn("Failed to read RustMap config from {}", this.configFile, e);
            return;
        }

        this.enableStructurePrediction = getBool(props, "enableStructurePrediction", false);
        this.structureDisclaimerAccepted = getBool(props, "structureDisclaimerAccepted", false);
        this.structureSearchRadius = clampOption(
                getInt(props, "structureSearchRadius", 48_000), RADIUS_OPTIONS, 48_000);
        this.maxStructurePins = clampOption(
                getInt(props, "maxStructurePins", 320), MAX_PINS_OPTIONS, 320);
        int rawMask = getInt(props, "structureMask", StructurePin.DEFAULT_MASK);
        // Migrate pre-v0.8 16-bit full mask (65535) to the new 26-structure DEFAULT_MASK.
        if (rawMask == 0xFFFF) {
            rawMask = StructurePin.DEFAULT_MASK;
        }
        this.structureMask = rawMask & StructurePin.ALL_MASK;

        this.showTerrainView = getBool(props, "showTerrainView", true);
        this.showRealChunks = getBool(props, "showRealChunks", true);
        this.showChunkGrid = getBool(props, "showChunkGrid", false);
        this.showSlimeChunks = getBool(props, "showSlimeChunks", false);
        this.showSpawn = getBool(props, "showSpawn", true);
        this.showDeaths = getBool(props, "showDeaths", true);
        this.showDetails = getBool(props, "showDetails", false);

        this.enableDiskCache = getBool(props, "enableDiskCache", true);
        this.enableUiSounds = getBool(props, "enableUiSounds", true);
        this.chunkExtractionBudget = clampOption(
                getInt(props, "chunkExtractionBudget", 8), CHUNK_BUDGET_OPTIONS, 8);
    }

    public void save() {
        if (this.configFile == null) {
            return;
        }
        Properties props = new Properties();
        props.setProperty("enableStructurePrediction", Boolean.toString(this.enableStructurePrediction));
        props.setProperty("structureDisclaimerAccepted", Boolean.toString(this.structureDisclaimerAccepted));
        props.setProperty("structureSearchRadius", Integer.toString(this.structureSearchRadius));
        props.setProperty("maxStructurePins", Integer.toString(this.maxStructurePins));
        props.setProperty("structureMask", Integer.toString(this.structureMask));

        props.setProperty("showTerrainView", Boolean.toString(this.showTerrainView));
        props.setProperty("showRealChunks", Boolean.toString(this.showRealChunks));
        props.setProperty("showChunkGrid", Boolean.toString(this.showChunkGrid));
        props.setProperty("showSlimeChunks", Boolean.toString(this.showSlimeChunks));
        props.setProperty("showSpawn", Boolean.toString(this.showSpawn));
        props.setProperty("showDeaths", Boolean.toString(this.showDeaths));
        props.setProperty("showDetails", Boolean.toString(this.showDetails));

        props.setProperty("enableDiskCache", Boolean.toString(this.enableDiskCache));
        props.setProperty("enableUiSounds", Boolean.toString(this.enableUiSounds));
        props.setProperty("chunkExtractionBudget", Integer.toString(this.chunkExtractionBudget));

        try {
            Files.createDirectories(this.configFile.getParent());
            try (OutputStream out = Files.newOutputStream(this.configFile)) {
                props.store(out, "RustMap client configuration");
            }
        } catch (IOException e) {
            LOGGER.warn("Failed to save RustMap config to {}", this.configFile, e);
        }
    }

    public void resetDefaults() {
        this.enableStructurePrediction = false;
        this.structureDisclaimerAccepted = false;
        this.structureSearchRadius = 48_000;
        this.maxStructurePins = 320;
        this.structureMask = StructurePin.DEFAULT_MASK;
        this.showTerrainView = true;
        this.showRealChunks = true;
        this.showChunkGrid = false;
        this.showSlimeChunks = false;
        this.showSpawn = true;
        this.showDeaths = true;
        this.showDetails = false;
        this.enableDiskCache = true;
        this.enableUiSounds = true;
        this.chunkExtractionBudget = 8;
        save();
    }

    public static int nextOption(int current, int[] options) {
        for (int i = 0; i < options.length; i++) {
            if (options[i] == current) {
                return options[(i + 1) % options.length];
            }
        }
        return options[0];
    }

    private static boolean getBool(Properties props, String key, boolean fallback) {
        String val = props.getProperty(key);
        return val == null ? fallback : Boolean.parseBoolean(val.trim());
    }

    private static int getInt(Properties props, String key, int fallback) {
        String val = props.getProperty(key);
        if (val == null) {
            return fallback;
        }
        try {
            return Integer.parseInt(val.trim());
        } catch (NumberFormatException ignored) {
            return fallback;
        }
    }

    private static int clampOption(int val, int[] allowed, int fallback) {
        for (int opt : allowed) {
            if (opt == val) {
                return val;
            }
        }
        return fallback;
    }
}
