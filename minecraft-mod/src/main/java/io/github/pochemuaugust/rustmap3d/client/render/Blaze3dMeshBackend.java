package io.github.pochemuaugust.rustmap3d.client.render;

import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.buffers.GpuBuffer;
import com.mojang.renderpearl.api.commands.CommandEncoder;
import com.mojang.renderpearl.api.device.GpuDevice;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicLong;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;

/**
 * RenderPearl/Blaze3D implementation of {@link GlMeshBackend} that uploads pinned Rust FFM
 * {@link ByteBuffer} slices directly to {@link GpuBuffer} objects on both Vulkan and OpenGL.
 */
@Environment(EnvType.CLIENT)
public final class Blaze3dMeshBackend implements GlMeshBackend {
    private static final int VERTEX_USAGE = GpuBuffer.USAGE_VERTEX | GpuBuffer.USAGE_COPY_DST;
    private static final int INDEX_USAGE = GpuBuffer.USAGE_INDEX | GpuBuffer.USAGE_COPY_DST;

    private final AtomicLong nextId = new AtomicLong(1L);

    @Override
    public GpuMeshHandle createAndUpload(
            ByteBuffer vertexBuffer,
            int vertexCount,
            ByteBuffer indexBuffer,
            int indexCount
    ) {
        RenderSystem.assertOnRenderThread();
        GpuDevice device = RenderSystem.getDevice();
        GpuBuffer vb = device.createBuffer(() -> "rustmap3d_vb", VERTEX_USAGE, vertexBuffer);
        GpuBuffer ib = device.createBuffer(() -> "rustmap3d_ib", INDEX_USAGE, indexBuffer);
        return new GpuMeshHandle(this.nextId.getAndIncrement(), vb, ib, vertexCount, indexCount);
    }

    @Override
    public GpuMeshHandle reupload(
            GpuMeshHandle existing,
            ByteBuffer vertexBuffer,
            int vertexCount,
            ByteBuffer indexBuffer,
            int indexCount
    ) {
        RenderSystem.assertOnRenderThread();
        GpuDevice device = RenderSystem.getDevice();
        GpuBuffer vb = asBuffer(existing.vertexResource());
        GpuBuffer ib = asBuffer(existing.indexResource());

        int vBytes = vertexBuffer.remaining();
        int iBytes = indexBuffer.remaining();
        boolean canReuseVb = vb != null && !vb.isClosed() && vb.size() >= vBytes;
        boolean canReuseIb = ib != null && !ib.isClosed() && ib.size() >= iBytes;

        if (canReuseVb && canReuseIb) {
            CommandEncoder encoder = device.createCommandEncoder();
            encoder.writeToBuffer(vb.slice(0L, vBytes), vertexBuffer);
            encoder.writeToBuffer(ib.slice(0L, iBytes), indexBuffer);
            return new GpuMeshHandle(existing.id(), vb, ib, vertexCount, indexCount);
        }

        delete(existing);
        return createAndUpload(vertexBuffer, vertexCount, indexBuffer, indexCount);
    }

    @Override
    public void delete(GpuMeshHandle handle) {
        if (handle == null) {
            return;
        }
        RenderSystem.assertOnRenderThread();
        closeQuietly(asBuffer(handle.vertexResource()));
        closeQuietly(asBuffer(handle.indexResource()));
    }

    private static GpuBuffer asBuffer(Object resource) {
        return resource instanceof GpuBuffer buf ? buf : null;
    }

    private static void closeQuietly(GpuBuffer buf) {
        if (buf != null && !buf.isClosed()) {
            buf.close();
        }
    }
}
