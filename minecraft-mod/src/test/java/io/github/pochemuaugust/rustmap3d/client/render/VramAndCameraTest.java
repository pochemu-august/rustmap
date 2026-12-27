package io.github.pochemuaugust.rustmap3d.client.render;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter;
import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter.SectionPayload;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.NativeLibraryLoader;
import io.github.pochemuaugust.rustmap3d.bridge.VoxelMaterial;
import java.nio.ByteBuffer;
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
     * Strict GPU resource tracker verifying zero leaked or double-freed vertex/index handles.
     */
    private static final class TrackingGpuBackend implements GlMeshBackend {
        private long nextId = 1L;
        private final Set<Long> liveHandles = new HashSet<>();
        int createCalls;
        int reuploadCalls;
        int deleteCalls;

        @Override
        public GpuMeshHandle createAndUpload(
                ByteBuffer vertexBuffer, int vertexCount,
                ByteBuffer indexBuffer, int indexCount
        ) {
            assertTrue(vertexBuffer.isDirect() && indexBuffer.isDirect());
            assertTrue(vertexCount > 0 && indexCount > 0);
            assertEquals(vertexCount * 28, vertexBuffer.remaining());
            assertEquals(indexCount * 4, indexBuffer.remaining());
            long id = this.nextId++;
            assertTrue(this.liveHandles.add(id));
            this.createCalls++;
            return new GpuMeshHandle(id, "vb-" + id, "ib-" + id, vertexCount, indexCount);
        }

        @Override
        public GpuMeshHandle reupload(
                GpuMeshHandle existing,
                ByteBuffer vertexBuffer, int vertexCount,
                ByteBuffer indexBuffer, int indexCount
        ) {
            assertTrue(this.liveHandles.contains(existing.id()), "reupload on dead GPU handle");
            assertTrue(vertexBuffer.isDirect() && indexBuffer.isDirect());
            this.reuploadCalls++;
            return new GpuMeshHandle(
                    existing.id(),
                    existing.vertexResource(),
                    existing.indexResource(),
                    vertexCount,
                    indexCount
            );
        }

        @Override
        public void delete(GpuMeshHandle handle) {
            assertNotNull(handle);
            assertTrue(this.liveHandles.remove(handle.id()), "double/invalid GPU buffer delete");
            this.deleteCalls++;
        }

        int liveCount() {
            return this.liveHandles.size();
        }
    }

    @Test
    void vramManagerReusesBuffersOnRebuildAndFreesOnUnloadDimensionSwitchAndClose() {
        TrackingGpuBackend gpu = new TrackingGpuBackend();
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath());
             ChunkVramManager vram = new ChunkVramManager(gpu)) {

            VoxelMaterial grass = VoxelMaterial.solid(VoxelMaterial.packRgba(60, 180, 60, 255), 0);
            ChunkBatchWriter writer = new ChunkBatchWriter();
            writer.addChunk(0, 0, 0, List.of(SectionPayload.uniform(4, grass, null)));
            writer.addChunk(0, 1, 0, List.of()); // Empty all-void chunk -> 0 GPU buffers!
            bridge.ingestChunks(writer.toByteArray());

            int uploaded = vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16);
            assertEquals(2, uploaded);
            assertEquals(1, vram.drawableChunkCount());
            assertEquals(4L, vram.totalTriangles());
            assertEquals(1, gpu.liveCount());
            assertEquals(1, gpu.createCalls);

            assertEquals(0, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16));

            GpuMeshHandle m1 = vram.ensurePlayerMarker(bridge);
            GpuMeshHandle m2 = vram.ensurePlayerMarker(bridge);
            assertEquals(m1, m2);
            assertEquals(2, gpu.liveCount());

            writer.reset();
            writer.addChunk(0, 1, 0, List.of(SectionPayload.uniform(3, grass, null)));
            bridge.ingestChunks(writer.toByteArray());

            assertEquals(2, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 0, 16));
            assertEquals(1, gpu.reuploadCalls, "existing chunk must reupload in-place");
            assertEquals(2, vram.drawableChunkCount());
            assertEquals(3, gpu.liveCount());

            assertEquals(2, vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 2, 16));
            assertEquals(3, gpu.reuploadCalls);
            assertEquals(3, gpu.liveCount());

            // Moving focus far outside maxChunkRadius3d evicts distant 3D meshes from VRAM!
            vram.syncFrame(bridge, 0, 2000.0, 2000.0, (cx, cz) -> 2, 16, 4);
            assertEquals(0, vram.drawableChunkCount());
            assertEquals(1, gpu.liveCount()); // Only player marker remains

            // Returning focus reloads them cleanly.
            vram.syncFrame(bridge, 0, 0.0, 0.0, (cx, cz) -> 2, 16, 4);
            assertEquals(2, vram.drawableChunkCount());
            assertEquals(3, gpu.liveCount());

            // Switching dimension frees Overworld buffers immediately.
            vram.syncFrame(bridge, 1, 0.0, 0.0, (cx, cz) -> 0, 16);
            assertEquals(0, vram.drawableChunkCount());
            assertEquals(1, gpu.liveCount());

            assertEquals(1L, bridge.liveObjects());
        }
        assertEquals(0, gpu.liveCount());
    }

    @Test
    void cameraOrbitPanZoomVulkanAndOpenGlProjectionAndLodSelection() {
        MapCamera cam = new MapCamera();
        cam.centerOn(29_999_848.0, 80.0, -19_999_992.0);

        Vector3f rel = cam.chunkRelativeOffset(1_874_990, -1_250_000, new Vector3f());
        assertTrue(Math.abs(rel.x) < 500.0f);
        assertTrue(Math.abs(rel.z) < 500.0f);

        // Verify both OpenGL (zZeroToOne = false) and Vulkan (zZeroToOne = true) projections!
        for (boolean zZeroToOne : new boolean[]{false, true}) {
            Matrix4f vp = cam.buildViewProjectionMatrix(1920, 1080, zZeroToOne, new Matrix4f());
            Vector3f targetRel = cam.worldRelativeOffset(
                    cam.targetX(), cam.targetY(), cam.targetZ(), new Vector3f());
            Vector4f clip = new Vector4f(targetRel, 1.0f).mul(vp);
            assertTrue(clip.w > 0.0f);
            assertEquals(0.0f, clip.x / clip.w, 1.0e-4f);
            assertEquals(0.0f, clip.y / clip.w, 1.0e-4f);
            float ndcZ = clip.z / clip.w;
            if (zZeroToOne) {
                assertTrue(ndcZ > 0.0f && ndcZ < 1.0f, "Vulkan NDC Z must be in (0, 1)");
            } else {
                assertTrue(ndcZ > -1.0f && ndcZ < 1.0f, "OpenGL NDC Z must be in (-1, 1)");
            }
        }

        cam.orbit(-200.0, 999.0);
        assertEquals(MapCamera.MAX_PITCH_DEG, cam.pitchDeg(), 1.0e-4f);
        assertEquals(340.0f, cam.yawDeg(), 1.0e-4f);
        cam.orbit(0.0, -999.0);
        assertEquals(MapCamera.MIN_PITCH_DEG, cam.pitchDeg(), 1.0e-4f);

        cam.zoom(1000.0);
        assertEquals(MapCamera.MIN_DISTANCE, cam.distance(), 1.0e-4f);
        cam.zoom(-1000.0);
        assertEquals(MapCamera.MAX_DISTANCE, cam.distance(), 1.0e-4f);

        cam.resetOrientation();
        cam.centerOn(0.0, 64.0, 0.0);
        cam.panHorizontal(20.0, 10.0);
        assertEquals(10.0, cam.targetX(), 1.0e-4);
        assertEquals(-20.0, cam.targetZ(), 1.0e-4);

        // 2D pan drag moves opposite to drag direction.
        cam.pan2dScreenDrag(10.0, -5.0, 2.0);
        assertEquals(-10.0, cam.targetX(), 1.0e-4);
        assertEquals(-10.0, cam.targetZ(), 1.0e-4);

        Matrix3f markerMat = cam.playerMarkerTransform(90.0f, new Matrix3f());
        Vector3f nose = markerMat.transform(new Vector3f(0.0f, 0.0f, 1.0f));
        assertTrue(nose.x < -1.0f);
        assertEquals(0.0f, nose.z, 1.0e-3f);

        cam.centerOn(8.0, 64.0, 8.0);
        assertEquals(0, cam.selectLod(0, 0));
        assertEquals(1, cam.selectLod(10, 0));
        assertEquals(2, cam.selectLod(20, 0));
        assertEquals(3, cam.selectLod(40, 0));
        assertEquals(4, cam.selectLod(80, 0));
    }
}
