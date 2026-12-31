package io.github.pochemuaugust.rustmap.client;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.pochemuaugust.rustmap.bridge.StructurePin;
import io.github.pochemuaugust.rustmap.client.RustMapClient.DeathPoint;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.zip.GZIPOutputStream;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

class StorageAndConfigSecurityTest {

    @Test
    void sanitizeBlocksPathTraversalWindowsDevicesAndOverlongNames() {
        assertEquals("default", WorldMapDiskStorage.sanitize(null));
        assertEquals("default", WorldMapDiskStorage.sanitize("   "));
        String traversed = WorldMapDiskStorage.sanitize("../../etc/passwd:evil\\dir");
        assertFalse(traversed.contains("."));
        assertFalse(traversed.contains("/"));
        assertFalse(traversed.contains("\\"));
        assertFalse(traversed.contains(":"));

        assertEquals("w_CON", WorldMapDiskStorage.sanitize("CON"));
        assertEquals("w_nul", WorldMapDiskStorage.sanitize("nul"));
        assertEquals("w_COM1", WorldMapDiskStorage.sanitize("COM1"));
        assertEquals("w_LPT9", WorldMapDiskStorage.sanitize("LPT9"));

        String overlong = "a".repeat(250);
        assertEquals(96, WorldMapDiskStorage.sanitize(overlong).length());
    }

    @Test
    void diskStoragePersistsRegionsSurvivesCorruptLinesAndRejectsOversizedRegionEntries(
            @TempDir Path tempDir
    ) throws Exception {
        WorldMapDiskStorage storage = new WorldMapDiskStorage();
        try {
            storage.openWorld(tempDir, "../sp_TestWorld");
            byte[] samplePayload = new byte[]{0x52, 0x4D, 0x33, 0x42, 1, 0, 1, 0, 0, 0};
            storage.recordChunk("minecraft:overworld", 2, -3, samplePayload);
            storage.saveDeaths(List.of(new DeathPoint("minecraft:overworld", 10, 64, -20)));
            storage.flushAndCloseWorld();

            // Inject a malformed line alongside valid entries in deaths.txt and waypoints.txt.
            Path worldDir = tempDir.resolve("rustmap").resolve("worlds")
                    .resolve(WorldMapDiskStorage.sanitize("../sp_TestWorld"));
            Files.writeString(
                    worldDir.resolve("deaths.txt"),
                    "corrupt;not_an_int;0;0\nminecraft:overworld;10;64;-20\n",
                    StandardCharsets.UTF_8
            );
            Files.writeString(
                    worldDir.resolve("waypoints.txt"),
                    "bad\tline\n"
                            + "id1\tBase\tminecraft:overworld\t100\t70\t-200\tff5ec28b\t99\ttrue\n",
                    StandardCharsets.UTF_8
            );

            // Inject a malicious .rmr region claiming an oversized (>64 KiB) chunk payload.
            Path netherDir = worldDir.resolve("the_nether");
            Files.createDirectories(netherDir);
            try (DataOutputStream out = new DataOutputStream(
                    new GZIPOutputStream(Files.newOutputStream(netherDir.resolve("r.0.0.rmr"))))) {
                out.writeInt(0x524D5231);
                out.writeInt(1);
                out.writeInt(0);
                out.writeInt(0);
                out.writeInt(1024 * 1024); // > 64 KiB cap -> must be rejected without allocation
            }

            WorldMapDiskStorage.WorldSessionData restored =
                    storage.openWorld(tempDir, "../sp_TestWorld");
            assertEquals(1, restored.deaths().size());
            assertEquals(10, restored.deaths().get(0).x());
            assertEquals(1, restored.waypoints().size());
            assertEquals("Base", restored.waypoints().get(0).name());
            assertEquals(7, restored.waypoints().get(0).iconIndex()); // clamped to [0, 7]

            List<byte[]> chunks = List.of();
            for (int i = 0; i < 40 && chunks.isEmpty(); i++) {
                Thread.sleep(20L);
                chunks = storage.drainLoadedChunks(16);
            }
            assertEquals(1, chunks.size());
            assertArrayEquals(samplePayload, chunks.get(0));
        } finally {
            storage.shutdown();
        }
    }

    @Test
    void configClampsInvalidOptionsAndMigratesLegacyMask(@TempDir Path tempDir) throws IOException {
        Path cfgDir = tempDir.resolve("config");
        Files.createDirectories(cfgDir);
        Files.writeString(
                cfgDir.resolve("rustmap.properties"),
                "enableStructurePrediction=false\n"
                        + "structureSearchRadius=9999999\n"
                        + "maxStructurePins=-50\n"
                        + "chunkExtractionBudget=not_a_number\n"
                        + "structureMask=65535\n",
                StandardCharsets.UTF_8
        );

        RustMapConfig cfg = new RustMapConfig();
        cfg.load(tempDir);
        assertFalse(cfg.enableStructurePrediction);
        assertEquals(48_000, cfg.structureSearchRadius);
        assertEquals(320, cfg.maxStructurePins);
        assertEquals(8, cfg.chunkExtractionBudget);
        assertTrue(cfg.showTerrainView);
        assertEquals(StructurePin.DEFAULT_MASK, cfg.structureMask);
        assertEquals(0xFF7070D6, BiomeCatalog.colorForId("frozen_ocean"));
    }

    @Test
    void structurePinUnpacksSignedYVariantsAndKindLosslessly() {
        int packed = ((-27 & 0xFFFF) << 16)
                | (StructurePin.VARIANT_PORTAL_GIANT << 8)
                | StructurePin.ANCIENT_CITY;
        StructurePin pin = StructurePin.fromPacked(9992, 4311, packed);
        assertEquals(9992, pin.blockX());
        assertEquals(4311, pin.blockZ());
        assertEquals(StructurePin.ANCIENT_CITY, pin.kind());
        assertTrue(pin.hasStartY());
        assertEquals(-27, pin.startY());
        assertTrue(pin.hasVariant(StructurePin.VARIANT_PORTAL_GIANT));
    }
}
