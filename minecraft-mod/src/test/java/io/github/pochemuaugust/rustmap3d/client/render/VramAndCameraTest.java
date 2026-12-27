package io.github.pochemuaugust.rustmap3d.client.render;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter;
import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter.SectionPayload;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap3d.bridge.VoxelMaterial;
import java.nio.file.Path;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.joml.Matrix3f;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import org.joml.Vector4f;
import org.junit.jupiter.api.Test;

class VramAndCameraTest {

    private static Path nativeLibPath() {
        String prop = System.getProperty("rustmap3d.test.nativeLib");
        if (prop == null || prop.isBlank()) {
            throw new IllegalStateException("System property rustmap3d.test.nativeLib is not set");
        }
        return Path.of(prop);
    }

    /**
     * Strict GL resource tracker verifying zero leaked or double-freed VAO/VBO/EBO ids.
     */
    private static final class TrackingGlBackend implements GlMeshBackend {
        private int nextId = 1;
        private final Set<Integer> liveVaos = new HashSet<>();
        private final Set<Integer> liveVbos = new HashSet<>();
        private final Set<Integer> liveEbos = new HashSet<>();
        int createCalls;
        int reuploadCalls;
        int deleteCalls;

        @Override
        public GpuMeshHandle createAndUpload(
                long vAddr, long vLen, int vCount,
                long iAddr, long iLen, int iCount
        ) {
            assertNotEquals(0L, vAddr);
            assertNotEquals(0L, iAddr);
            assertTrue(vCount > 0 && iCount > 0);
            int vao = this.nextId++;
            int vbo = this.nextId++;
            int ebo = this.nextId++;
            assertTrue(this.liveVaos.add(vao));
            assertTrue(this.liveVbos.add(vbo));
            assertTrue(this.liveEbos.add(ebo));
            this.createCalls++;
            return new GpuMeshHandle(vao, vbo, ebo, vCount, iCount);
        }

        @Override
        public GpuMeshHandle reupload(
                GpuMeshHandle existing,
                long vAddr, long vLen, int vCount,
                long iAddr, long iLen, int iCount
        ) {
            assertTrue(this.liveVaos.contains(existing.vao()), "reupload on dead VAO");
            assertTrue(this.liveVbos.contains(existing.vbo()), "reupload on dead VBO");
            assertTrue(this.liveEbos.contains(existing.ebo()), "reupload on dead EBO");
            assertNotEquals(0L, vAddr);
            assertNotEquals(0L, iAddr);
            this.reuploadCalls++;
            return new GpuMeshHandle(existing.vao(), existing.vbo(), existing.ebo(), vCount, iCount);
        }

        @Override
        public void delete(GpuMeshHandle handle) {
            assertNotNull(handle);
            assertTrue(this.liveVaos.remove(handle.vao()), "double/invalid VAO delete");
            assertTrue(this.liveVbos.remove(handle.vbo()), "double/invalid VBO delete");
            assertTrue(this.liveEbos.remove(handle.ebo()), "double/invalid EBO delete");
            this.deleteCalls++;
        }

        int totalLiveObjects() {
            return this.liveVaos.size() + this.liveVbos.size() + this.liveEbos.size();
        }
    }

    @Test
    void vramManagerReusesBuffersOnRebuildAndFreesOnUnloadDimensionSwitchAndClose() {
        TrackingGlBackend gl = new TrackingGlBackend();
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath());
             ChunkVramManager vram = new ChunkVramManager(gl)) {

            VoxelMaterial grass = VoxelMaterial.solid(VoxelMaterial.packRgba(60, 180, 60, 255), 0);
            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(4, grass, null)));
            writer.addChunk(0, 1, 0, List.of()); // Empty all-void chunk -> must allocate 0 GL buffers!
            bridge.ingestChunks(writer.toByteArray());

            // Initial sync uploads (0, 0) (1 top quad + 1 East cliff quad facing void (1, 0) = 4 tris)
            // and skips allocating GL buffers for all-void (1, 0).
            int uploaded = vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16);
            assertEquals(2, uploaded);
            assertEquals(1, vram.drawableChunkCount());
            assertEquals(4L, vram.totalTriangles());
            assertEquals(3, gl.totalLiveObjects());
            assertEquals(1, gl.createCalls);

            // Second sync with unchanged epochs & LOD performs 0 uploads!
            assertEquals(0, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16));

            // Player marker is allocated once and reused across frames (+3 GL objects = 6 total).
            GpuMeshHandle m1 = vram.ensurePlayerMarker(bridge);
            GpuMeshHandle m2 = vram.ensurePlayerMarker(bridge);
            assertEquals(m1, m2);
            assertEquals(6, gl.totalLiveObjects());

            // Modifying neighbour (1, 0) to lower terrain bumps (0, 0)'s meshEpoch:
            // (0, 0) must REUPLOAD in-place (0 new VAOs leaked!), while (1, 0) allocates its own VAO.
            writer.reset();
            writer.addChunk(0, 1, 0, List.of(SectionPayload.uniform(3, grass, null)));
            bridge.ingestChunks(writer.toByteArray());

            assertEquals(2, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16));
            assertEquals(1, gl.reuploadCalls, "existing chunk must reupload in-place");
            assertEquals(2, vram.drawableChunkCount());
            assertEquals(9, gl.totalLiveObjects()); // 2 chunks * 3 + 1 marker * 3

            // Changing LOD (0 -> 2) also reuploads in-place without allocating extra VAOs!
            assertEquals(2, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 2, 16));
            assertEquals(3, gl.reuploadCalls);
            assertEquals(9, gl.totalLiveObjects());

            // Replacing (1, 0) with an empty void chunk deletes (1, 0)'s VAO/VBO/EBO immediately!
            writer.reset();
            writer.addChunk(0, 1, 0, List.of());
            bridge.ingestChunks(writer.toByteArray());
            vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 2, 16);
            assertEquals(1, vram.drawableChunkCount());
            assertEquals(6, gl.totalLiveObjects());

            // Unloading (0, 0) via removeChunk immediately frees its VAO/VBO/EBO on syncFrame!
            bridge.removeChunk(0, 0, 0);
            vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 2, 16);
            assertEquals(0, vram.drawableChunkCount());
            assertEquals(3, gl.totalLiveObjects()); // Only player marker remains

            // Re-add an Overworld chunk, then switch active dimension to Nether (dim 1):
            // Overworld VRAM buffers must be freed immediately upon dimension switch!
            writer.reset();
            writer.addChunk(0, 2, 2, List.of(SectionPayload.uniform(4, grass, null)));
            bridge.ingestChunks(writer.toByteArray());
            vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16);
            assertEquals(6, gl.totalLiveObjects());

            vram.syncFrame(bridge, 1, 0.0, 0.0, (cx, cz) -> 0, 16);
            assertEquals(0, vram.drawableChunkCount());
            assertEquals(3, gl.totalLiveObjects());

            assertEquals(1L, bridge.liveObjects());
        }
        // Closing ChunkVramManager frees the player marker too -> strictly 0 GL objects alive!
        assertEquals(0, gl.totalLiveObjects());
    }

    @Test
    void cameraOrbitPanZoomFarLandsPrecisionAndLodSelection() {
        MapCamera cam = new MapCamera();
        // Far-Lands precision check near X = 29,999,840 (chunk 1,874,990):
        cam.centerOn(29_999_848.0, 80.0, -19_999_992.0);

        Vector3f rel = cam.chunkRelativeOffset(1_874_990, -1_250_000, new Vector3f());
        assertTrue(Math.abs(rel.x) < 500.0f, "camera-relative X stays small: " + rel.x);
        assertTrue(Math.abs(rel.z) < 500.0f, "camera-relative Z stays small: " + rel.z);

        // Camera target itself projects directly onto screen center (NDC x=0, y=0)!
        Matrix4f vp = cam.buildViewProjectionMatrix(1920, 1080, new Matrix4f());
        Vector3f targetRel = cam.worldRelativeOffset(
                cam.targetX(), cam.targetY(), cam.targetZ(), new Vector3f());
        Vector4f clip = new Vector4f(targetRel, 1.0f).mul(vp);
        assertTrue(clip.w > 0.0f);
        assertEquals(0.0f, clip.x / clip.w, 1.0e-4f);
        assertEquals(0.0f, clip.y / clip.w, 1.0e-4f);

        // Orbit clamps pitch to [15, 89] and wraps yaw into [0, 360).
        cam.orbit(-200.0, 999.0);
        assertEquals(MapCamera.MAX_PITCH_DEG, cam.pitchDeg(), 1.0e-4f);
        assertEquals(340.0f, cam.yawDeg(), 1.0e-4f);
        cam.orbit(0.0, -999.0);
        assertEquals(MapCamera.MIN_PITCH_DEG, cam.pitchDeg(), 1.0e-4f);

        // Zoom clamps within [MIN_DISTANCE, MAX_DISTANCE].
        cam.zoom(1000.0);
        assertEquals(MapCamera.MIN_DISTANCE, cam.distance(), 1.0e-4f);
        cam.zoom(-1000.0);
        assertEquals(MapCamera.MAX_DISTANCE, cam.distance(), 1.0e-4f);

        // Reset + pan North-up (`yaw = 180` -> forward moves toward -Z, right moves toward +X).
        cam.resetOrientation();
        cam.centerOn(0.0, 64.0, 0.0);
        cam.panHorizontal(20.0, 10.0);
        assertEquals(10.0, cam.targetX(), 1.0e-4);
        assertEquals(-20.0, cam.targetZ(), 1.0e-4);

        // Player marker nose `(0, 0, 1)` rotated by Minecraft yaw = 90 (West, -X) points along -X!
        Matrix3f markerMat = cam.playerMarkerTransform(90.0f, new Matrix3f());
        Vector3f nose = markerMat.transform(new Vector3f(0.0f, 0.0f, 1.0f));
        assertTrue(nose.x < -1.0f);
        assertEquals(0.0f, nose.z, 1.0e-3f);

        // Distance-based LOD progression (0 near target -> 4 far away).
        cam.centerOn(8.0, 64.0, 8.0);
        assertEquals(0, cam.selectLod(0, 0));
        assertEquals(1, cam.selectLod(10, 0));
        assertEquals(2, cam.selectLod(20, 0));
        assertEquals(3, cam.selectLod(40, 0));
        assertEquals(4, cam.selectLod(80, 0));
    }
}
