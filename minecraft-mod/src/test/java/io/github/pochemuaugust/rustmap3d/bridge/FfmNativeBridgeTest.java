package io.github.pochemuaugust.rustmap3d.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter.SectionPayload;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import org.junit.jupiter.api.Test;

class FfmNativeBridgeTest {

    private static Path nativeLibPath() {
        String prop = System.getProperty("rustmap3d.test.nativeLib");
        if (prop == null || prop.isBlank()) {
            throw new IllegalStateException("System property rustmap3d.test.nativeLib is not set");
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
    void speculativeSeedGenerationRealOverrideAnd2dMapRender() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            long baseline = bridge.liveObjects();

            bridge.setWorldSeed(true, 123456789L);
            bridge.setSpeculativeRadius(4);
            int generated = bridge.updateSpeculative(0, 0, 0, 500);
            assertEquals(81, generated); // (2*4 + 1)^2 = 81 chunks
            assertEquals(81, bridge.cacheStats().speculativeChunks());
            assertEquals(81, bridge.listResidentChunks(0).size());

            // Real chunk at (0, 0) seamlessly overrides speculative chunk without changing count.
            VoxelMaterial brightRed = VoxelMaterial.solid(VoxelMaterial.packRgba(255, 0, 0, 255), 0);
            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(5, brightRed, null)));
            assertEquals(1, bridge.ingestChunks(writer.toByteArray()));
            assertEquals(81, bridge.listResidentChunks(0).size());

            // 2D parallel map render into direct ByteBuffer shows bright red real chunk at center.
            ByteBuffer rgba = ByteBuffer.allocateDirect(32 * 32 * 4);
            bridge.render2dMap(0, 8.0, 8.0, 1.0f, 32, 32, rgba);
            int centerOff = (16 * 32 + 16) * 4;
            int r = Byte.toUnsignedInt(rgba.get(centerOff));
            int g = Byte.toUnsignedInt(rgba.get(centerOff + 1));
            int b = Byte.toUnsignedInt(rgba.get(centerOff + 2));
            int a = Byte.toUnsignedInt(rgba.get(centerOff + 3));
            assertTrue(r > 200, "center red channel expected > 200, got " + r);
            assertEquals(0, g);
            assertEquals(0, b);
            assertEquals(255, a);

            assertEquals(baseline, bridge.liveObjects());
        }
    }

    @Test
    void zeroCopyUploadersAndResidentChunkTracking() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            long baseline = bridge.liveObjects();

            int[] markerCounts = new int[2];
            bridge.uploadPlayerMarkerMesh((vBuf, vCount, iBuf, iCount) -> {
                assertTrue(vBuf.isDirect());
                assertTrue(iBuf.isDirect());
                assertEquals(vCount * 28, vBuf.remaining());
                assertEquals(iCount * 4, iBuf.remaining());
                markerCounts[0] = vCount;
                markerCounts[1] = iCount;
            });
            assertEquals(24, markerCounts[0]);
            assertEquals(24, markerCounts[1]);
            assertEquals(baseline, bridge.liveObjects());

            VoxelMaterial stone = VoxelMaterial.solid(VoxelMaterial.packRgba(120, 120, 120, 255), 0);
            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(4, stone, null)));
            writer.addChunk(0, 1, 0, List.of(SectionPayload.uniform(4, stone, null)));
            assertEquals(2, bridge.ingestChunks(writer.toByteArray()));

            List<ResidentChunkMeta> resident = bridge.listResidentChunks(0);
            assertEquals(2, resident.size());
            assertEquals(List.of(), bridge.listResidentChunks(1));
            long epoch00Before = resident.get(0).meshEpoch();

            assertFalse(bridge.uploadChunkMesh(0, 5, 5, 0, (vb, vc, ib, ic) -> {
                throw new AssertionError("Should not invoke uploader for missing chunk");
            }));

            assertTrue(bridge.uploadChunkMesh(0, 0, 0, 0, (vBuf, vCount, iBuf, iCount) -> {
                assertTrue(vBuf.isDirect());
                assertTrue(iBuf.isDirect());
                assertEquals(4, vCount);
                assertEquals(6, iCount);
            }));
            assertEquals(baseline, bridge.liveObjects());

            bridge.removeChunk(0, 1, 0);
            List<ResidentChunkMeta> afterRemove = bridge.listResidentChunks(0);
            assertEquals(1, afterRemove.size());
            assertEquals(0, afterRemove.get(0).chunkX());
            assertTrue(afterRemove.get(0).meshEpoch() > epoch00Before);
        }
    }

    @Test
    void dimensionKeyResolutionMatchesRustCore() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(0, bridge.dimensionFromKey("minecraft:overworld"));
            assertEquals(1, bridge.dimensionFromKey("minecraft:the_nether"));
            assertEquals(2, bridge.dimensionFromKey("minecraft:the_end"));
            assertEquals(2, bridge.dimensionFromKey("the_end"));
            assertEquals(NativeBridge.DIMENSION_UNKNOWN, bridge.dimensionFromKey("custom:void"));
            assertEquals(NativeBridge.DIMENSION_UNKNOWN, bridge.dimensionFromKey(""));
        }
    }

    @Test
    void playerUpdateRoundTripAndDescription() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(Optional.empty(), bridge.describeContext());

            PlayerInfo info = bridge.updatePlayer(-17.5, 70.2, 520.0, -450.0f, 120.0f, 0);
            assertEquals(-18, info.blockX());
            assertEquals(70, info.blockY());
            assertEquals(520, info.blockZ());
            assertEquals(-2, info.chunkX());
            assertEquals(32, info.chunkZ());
            assertEquals(-1, info.regionX());
            assertEquals(1, info.regionZ());
            assertEquals(4, info.sectionY());
            assertEquals(3, info.facingId());
            assertEquals("east", info.facingName());
            assertEquals(0, info.dimensionId());
            assertTrue(info.inBuildRange());
            assertEquals(1L, info.updateCount());
            assertEquals(270.0f, info.yaw(), 1.0e-4f);
            assertEquals(90.0f, info.pitch(), 1.0e-4f);

            String summary = bridge.describeContext().orElseThrow();
            assertEquals(
                    "[minecraft:overworld] block (-18, 70, 520) chunk (-2, 32) region (-1, 1) "
                            + "section 4 facing east yaw 270.0 pitch 90.0 updates 1 cached_chunks 0",
                    summary
            );

            PlayerInfo netherHigh = bridge.updatePlayer(0.0, 260.0, 0.0, 0.0f, 0.0f, 1);
            assertFalse(netherHigh.inBuildRange());
            assertEquals(2L, netherHigh.updateCount());
            assertEquals("south", netherHigh.facingName());
        }
    }

    @Test
    void batchChunkIngestionMeshingCullingLodAndZeroLeaks() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            long baselineLive = bridge.liveObjects();
            assertNull(ChunkBatchWriter.packBlockLight(new byte[ChunkBatchWriter.SECTION_VOLUME]));

            VoxelMaterial grass = VoxelMaterial.solid(VoxelMaterial.packRgba(60, 180, 60, 255), 0);
            VoxelMaterial stone = VoxelMaterial.solid(VoxelMaterial.packRgba(120, 120, 120, 255), 0);

            byte[] rawLight = new byte[ChunkBatchWriter.SECTION_VOLUME];
            rawLight[ChunkBatchWriter.voxelIndex(2, 15, 2)] = 14;
            byte[] packedLight = ChunkBatchWriter.packBlockLight(rawLight);

            int[] u8Indices = new int[ChunkBatchWriter.SECTION_VOLUME];
            for (int i = 0; i < u8Indices.length; i++) {
                u8Indices[i] = 1;
            }

            List<VoxelMaterial> largePalette = new ArrayList<>(260);
            largePalette.add(VoxelMaterial.AIR);
            for (int i = 1; i < 260; i++) {
                largePalette.add(VoxelMaterial.solid(VoxelMaterial.fromRgb24(0x204000 + i, 255), 0));
            }
            int[] u16Indices = new int[ChunkBatchWriter.SECTION_VOLUME];
            for (int i = 0; i < u16Indices.length; i++) {
                u16Indices[i] = 1 + (i % 259);
            }

            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(4, grass, null)));
            writer.addChunk(0, 1, 0, List.of(
                    SectionPayload.paletted(3, List.of(VoxelMaterial.AIR, stone), u8Indices, packedLight)
            ));
            writer.addChunk(0, 0, 1, List.of(
                    SectionPayload.paletted(4, largePalette, u16Indices, null)
            ));

            assertEquals(3, bridge.ingestChunks(writer.toByteArray()));
            assertEquals(Optional.empty(), bridge.buildChunkMesh(0, 99, 99, 0));

            MeshPayload mesh00 = bridge.buildChunkMesh(0, 0, 0, 0).orElseThrow();
            assertEquals(8, mesh00.vertexCount());
            assertEquals(4, mesh00.triangleCount());

            ByteBuffer vb = mesh00.vertexBufferView();
            assertEquals(80.0f, vb.getFloat(4), 1.0e-4f);
            ByteBuffer ib = mesh00.indexBufferView();
            assertEquals(0, ib.getInt(0));

            MeshPayload mesh00Hit = bridge.buildChunkMesh(0, 0, 0, 0).orElseThrow();
            assertEquals(8, mesh00Hit.vertexCount());
            assertEquals(baselineLive, bridge.liveObjects());

            MeshPayload noisyLod0 = bridge.buildChunkMesh(0, 0, 1, 0).orElseThrow();
            MeshPayload noisyLod4 = bridge.buildChunkMesh(0, 0, 1, 4).orElseThrow();
            assertTrue(noisyLod0.vertexCount() >= 1024);
            assertEquals(4, noisyLod4.vertexCount());

            writer.reset();
            writer.addChunk(0, 1, 0, List.of(SectionPayload.uniform(4, grass, null)));
            assertEquals(1, bridge.ingestChunks(writer.toByteArray()));
            MeshPayload mesh00AfterNeighborRaise = bridge.buildChunkMesh(0, 0, 0, 0).orElseThrow();
            assertEquals(4, mesh00AfterNeighborRaise.vertexCount());

            bridge.clearCache();
            assertEquals(0, bridge.cacheStats().cachedChunks());
            assertEquals(baselineLive, bridge.liveObjects());
        }
    }

    @Test
    void invalidInputsThrowWithoutCorruptingContext() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(Double.NaN, 64.0, 0.0, 0.0f, 0.0f, 0)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(50_000_000.0, 64.0, 0.0, 0.0f, 0.0f, 0)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(0.0, 64.0, 0.0, 0.0f, 0.0f, 99)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.ingestChunks(new byte[]{1, 2, 3})
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.buildChunkMesh(0, 0, 0, 5)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.listResidentChunks(99)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.removeChunk(99, 0, 0)
            );

            assertEquals(Optional.empty(), bridge.describeContext());
            PlayerInfo ok = bridge.updatePlayer(1.0, 64.0, 1.0, 0.0f, 0.0f, 0);
            assertEquals(1L, ok.updateCount());
        }
    }

    @Test
    void useAfterCloseThrowsIllegalState() {
        NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath());
        bridge.close();
        bridge.close();
        assertThrows(IllegalStateException.class, bridge::abiVersion);
    }

    @Test
    void bundledClasspathExtractionLoadsAndClosesCleanly() {
        try (NativeBridge bridge = NativeLibraryLoader.loadBundled()) {
            assertEquals(NativeBridge.EXPECTED_ABI_VERSION, bridge.abiVersion());
            PlayerInfo info = bridge.updatePlayer(0.0, 64.0, 0.0, 0.0f, 0.0f, 0);
            assertEquals(0, info.chunkX());
            assertEquals(0, info.chunkZ());
        }
    }
}
