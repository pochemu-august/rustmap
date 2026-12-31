package io.github.pochemuaugust.rustmap.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.pochemuaugust.rustmap.bridge.ChunkBatchWriter.SectionPayload;
import io.github.pochemuaugust.rustmap.client.render.Map2dCamera;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.List;
import java.util.Optional;
import org.junit.jupiter.api.Test;

class FfmNativeBridgeTest {

    private static Path nativeLibPath() {
        String prop = System.getProperty("rustmap.test.nativeLib");
        if (prop == null || prop.isBlank()) {
            throw new IllegalStateException("System property rustmap.test.nativeLib is not set");
        }
        return Path.of(prop);
    }

    @Test
    void abiVersionAndZeroLeakLifecycle() {
        try (NativeBridge probe = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(NativeBridge.EXPECTED_ABI_VERSION, probe.abiVersion());
            assertEquals(1L, probe.liveObjects());

            try (NativeBridge second = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
                assertEquals(2L, probe.liveObjects());
                second.updatePlayer(12.5, 64.0, -33.2, 180.0f, 0.0f, 0);
                Optional<String> desc = second.describeContext();
                assertTrue(desc.isPresent());
                assertEquals(2L, probe.liveObjects());
            }

            assertEquals(1L, probe.liveObjects());
        }
    }

    @Test
    void infiniteTiled2dRenderRealChunkOverlayAndWorldBounds() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            long baseline = bridge.liveObjects();

            assertEquals(Optional.empty(), bridge.sampleBiomeName(0, 0, 0));

            bridge.setWorldSeed(true, 123456789L);
            assertTrue(bridge.sampleBiomeName(0, 0, 0).isPresent());
            assertTrue(bridge.sampleBiomeName(0, 29_500_000, -29_500_000).isPresent());
            assertTrue(bridge.sampleBiomeName(1, -1024, 2048).isPresent());
            assertEquals(Optional.of("the_end"), bridge.sampleBiomeName(2, 0, 0));

            // Wait briefly for background stronghold & structure workers to finish (0ms main-thread stall).
            assertTrue(bridge.estimateWorldSpawn().isPresent());
            List<StructurePin> structs = List.of();
            for (int i = 0; i < 80; i++) {
                structs = bridge.findStructures(
                        0, -4096, 4096, -4096, 4096, StructurePin.ALL_MASK, 512);
                boolean hasStronghold =
                        structs.stream().anyMatch(p -> p.kind() == StructurePin.STRONGHOLD);
                boolean hasVillage =
                        structs.stream().anyMatch(p -> p.kind() == StructurePin.VILLAGE);
                if (hasStronghold && hasVillage && bridge.cacheStats().pendingStructures() == 0) {
                    break;
                }
                try {
                    Thread.sleep(25L);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                    break;
                }
            }
            assertFalse(structs.isEmpty());
            assertTrue(structs.stream().anyMatch(p -> p.kind() == StructurePin.VILLAGE));
            assertTrue(structs.stream().anyMatch(p -> p.kind() == StructurePin.STRONGHOLD));
            assertTrue(bridge.findNearestStructure(
                    0, 0, 0, StructurePin.bit(StructurePin.VILLAGE), 16_000).isPresent());
            assertTrue(bridge.findNearestBiome(0, 0, 0, "plains", 16_000).isPresent());

            // Ingest a bright red real chunk at (0, 0).
            VoxelMaterial brightRed = VoxelMaterial.solid(VoxelMaterial.packRgba(255, 0, 0, 255), 0);
            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(5, brightRed, null)));
            assertEquals(1, bridge.ingestChunks(writer.toByteArray()));

            // Render with real chunks ON -> center pixel (8, 8) must be bright red with alpha 255.
            ByteBuffer rgba = ByteBuffer.allocateDirect(64 * 64 * 4);
            bridge.render2dMap(0, 8.0, 8.0, 1.0f, 64, 64, NativeBridge.OVERLAY_REAL_CHUNKS, rgba);
            int centerOff = (32 * 64 + 32) * 4;
            assertTrue(Byte.toUnsignedInt(rgba.get(centerOff)) > 200);
            assertEquals(0, Byte.toUnsignedInt(rgba.get(centerOff + 1)));
            assertEquals(0, Byte.toUnsignedInt(rgba.get(centerOff + 2)));
            assertEquals(255, Byte.toUnsignedInt(rgba.get(centerOff + 3)));

            // Render with chunk grid + slime chunks enabled -> still opaque alpha 255.
            rgba.clear();
            bridge.render2dMap(
                    0,
                    8.0,
                    8.0,
                    1.0f,
                    64,
                    64,
                    NativeBridge.OVERLAY_CHUNK_GRID | NativeBridge.OVERLAY_SLIME_CHUNKS,
                    rgba
            );
            assertEquals(255, Byte.toUnsignedInt(rgba.get(centerOff + 3)));
            assertFalse(
                    Byte.toUnsignedInt(rgba.get(centerOff)) > 240
                            && Byte.toUnsignedInt(rgba.get(centerOff + 1)) == 0
                            && Byte.toUnsignedInt(rgba.get(centerOff + 2)) == 0
            );

            // Render Top-Down Realistic Terrain View + LOD Pyramid across Overworld, Nether & End.
            for (int dim = 0; dim < 3; dim++) {
                rgba.clear();
                bridge.render2dMap(
                        dim,
                        64.0,
                        -64.0,
                        4.0f,
                        64,
                        64,
                        NativeBridge.OVERLAY_TERRAIN_VIEW,
                        rgba
                );
                assertEquals(255, Byte.toUnsignedInt(rgba.get(centerOff + 3)));
            }

            // Render near the world border (±29,999,000) without OOM or crash.
            rgba.clear();
            bridge.render2dMap(0, 29_999_000.0, -29_999_000.0, 32.0f, 64, 64, 0, rgba);
            assertEquals(255, Byte.toUnsignedInt(rgba.get(centerOff + 3)));

            // Wait briefly for async tile worker to deliver background tiles.
            CacheStats stats = bridge.cacheStats();
            for (int i = 0; i < 60 && (stats.cachedTiles() < 1 || stats.pendingTiles() > 0); i++) {
                try {
                    Thread.sleep(20L);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                    break;
                }
                stats = bridge.cacheStats();
            }
            assertEquals(1, stats.cachedChunks());
            assertTrue(stats.cachedTiles() >= 1);

            bridge.clearCache();
            assertEquals(0, bridge.cacheStats().cachedChunks());
            assertEquals(0, bridge.cacheStats().cachedTiles());
            assertEquals(baseline, bridge.liveObjects());
        }
    }

    @Test
    void dimensionKeyResolutionAndPlayerUpdate() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(0, bridge.dimensionFromKey("minecraft:overworld"));
            assertEquals(1, bridge.dimensionFromKey("minecraft:the_nether"));
            assertEquals(2, bridge.dimensionFromKey("minecraft:the_end"));
            assertEquals(NativeBridge.DIMENSION_UNKNOWN, bridge.dimensionFromKey("custom:void"));

            assertNull(ChunkBatchWriter.packBlockLight(new byte[ChunkBatchWriter.SECTION_VOLUME]));

            PlayerInfo info = bridge.updatePlayer(-17.5, 70.2, 520.0, -450.0f, 120.0f, 0);
            assertEquals(-18, info.blockX());
            assertEquals(70, info.blockY());
            assertEquals(520, info.blockZ());
            assertEquals("east", info.facingName());
            assertTrue(info.inBuildRange());

            assertTrue(bridge.describeContext().orElseThrow().contains("minecraft:overworld"));
        }
    }

    @Test
    void map2dCameraBoundsZoomAndScreenProjection() {
        Map2dCamera cam = new Map2dCamera();
        cam.centerOn(50_000_000.0, -50_000_000.0);
        assertEquals(Map2dCamera.WORLD_LIMIT, cam.centerX());
        assertEquals(-Map2dCamera.WORLD_LIMIT, cam.centerZ());

        cam.centerOn(100.0, 200.0);
        cam.resetZoom();
        assertEquals(100, cam.screenToBlockX(400.0, 800));
        assertEquals(200, cam.screenToBlockZ(300.0, 600));

        cam.zoom(100.0);
        assertEquals(Map2dCamera.MIN_BLOCKS_PER_PIXEL, cam.blocksPerPixel(), 1e-6);
        cam.zoom(-100.0);
        assertEquals(Map2dCamera.MAX_BLOCKS_PER_PIXEL, cam.blocksPerPixel(), 1e-6);

        cam.resetZoom();
        cam.flyTo(600.0, -400.0, 2.0);
        for (int i = 0; i < 40; i++) {
            cam.tickSmooth(0.05);
        }
        assertEquals(600.0, cam.centerX(), 1.0);
        assertEquals(-400.0, cam.centerZ(), 1.0);
        assertEquals(2.0, cam.blocksPerPixel(), 0.05);

        int anchorBeforeX = cam.screenToBlockX(250.0, 800);
        int anchorBeforeZ = cam.screenToBlockZ(180.0, 600);
        cam.zoomSmoothAt(2.0, 250.0, 180.0, 800, 600);
        for (int i = 0; i < 40; i++) {
            cam.tickSmooth(0.05);
        }
        assertTrue(Math.abs(cam.screenToBlockX(250.0, 800) - anchorBeforeX) <= 2);
        assertTrue(Math.abs(cam.screenToBlockZ(180.0, 600) - anchorBeforeZ) <= 2);
    }

    @Test
    void invalidInputsAndBundledLibraryLifecycle() {
        try (NativeBridge bridge = NativeLibraryLoader.loadBundled()) {
            assertEquals(NativeBridge.EXPECTED_ABI_VERSION, bridge.abiVersion());
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(Double.NaN, 64.0, 0.0, 0.0f, 0.0f, 0)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.ingestChunks(new byte[]{1, 2, 3})
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.removeChunk(99, 0, 0)
            );
        }
    }
}
