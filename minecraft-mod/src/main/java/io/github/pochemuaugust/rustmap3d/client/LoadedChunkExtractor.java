package io.github.pochemuaugust.rustmap3d.client;

import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter;
import io.github.pochemuaugust.rustmap3d.bridge.ChunkBatchWriter.SectionPayload;
import io.github.pochemuaugust.rustmap3d.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap3d.bridge.VoxelMaterial;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Set;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.Minecraft;
import net.minecraft.client.color.block.BlockColors;
import net.minecraft.client.multiplayer.ClientChunkCache;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.material.MapColor;

/**
 * Extracts loaded client chunks around the player into a compact {@code RM3B} binary batch and
 * flushes them to the Rust core in a single FFI call.
 */
@Environment(EnvType.CLIENT)
public final class LoadedChunkExtractor {
    /** Default Chebyshev radius (in chunks) around the player synced per batch pass. */
    public static final int DEFAULT_SYNC_RADIUS = 4;
    /** Maximum chunks encoded into one batch call to keep client tick latency minimal. */
    public static final int MAX_CHUNKS_PER_SYNC = 25;

    private final ChunkBatchWriter batchWriter = new ChunkBatchWriter(64 * 1024);
    private final Set<SyncedChunkKey> syncedChunks = new HashSet<>();

    private record SyncedChunkKey(int dimensionId, long packedChunkPos) {
    }

    /** Clears tracking state (called on world/server disconnect). */
    public void reset() {
        this.syncedChunks.clear();
        this.batchWriter.reset();
    }

    /**
     * Scans loaded chunks within {@code radius} of {@code (centerChunkX, centerChunkZ)}, encodes up
     * to {@link #MAX_CHUNKS_PER_SYNC} unsynced chunks into one binary packet, and ingests them via
     * {@link NativeBridge#ingestChunks(byte[])}.
     *
     * @return number of chunks ingested in this pass
     */
    public int syncAroundPlayer(
            Minecraft client,
            ClientLevel level,
            NativeBridge bridge,
            int dimensionId,
            int centerChunkX,
            int centerChunkZ,
            int radius
    ) {
        ClientChunkCache chunkSource = level.getChunkSource();
        BlockColors blockColors = client.getBlockColors();
        this.batchWriter.reset();

        // Always re-snapshot the player's current chunk so local block edits show up immediately.
        this.syncedChunks.remove(new SyncedChunkKey(dimensionId, ChunkPos.asLong(centerChunkX, centerChunkZ)));

        for (int r = 0; r <= radius && this.batchWriter.chunkCount() < MAX_CHUNKS_PER_SYNC; r++) {
            for (int dz = -r; dz <= r && this.batchWriter.chunkCount() < MAX_CHUNKS_PER_SYNC; dz++) {
                for (int dx = -r; dx <= r && this.batchWriter.chunkCount() < MAX_CHUNKS_PER_SYNC; dx++) {
                    if (Math.max(Math.abs(dx), Math.abs(dz)) != r) {
                        continue;
                    }
                    int cx = centerChunkX + dx;
                    int cz = centerChunkZ + dz;
                    SyncedChunkKey key = new SyncedChunkKey(dimensionId, ChunkPos.asLong(cx, cz));
                    if (this.syncedChunks.contains(key)) {
                        continue;
                    }
                    LevelChunk chunk = chunkSource.getChunk(cx, cz, ChunkStatus.FULL, false);
                    if (chunk == null) {
                        continue;
                    }
                    encodeLoadedChunk(level, blockColors, chunk, dimensionId, cx, cz);
                    this.syncedChunks.add(key);
                }
            }
        }

        if (this.batchWriter.chunkCount() == 0) {
            return 0;
        }
        return bridge.ingestChunks(this.batchWriter.toByteArray());
    }

    private void encodeLoadedChunk(
            ClientLevel level,
            BlockColors blockColors,
            LevelChunk chunk,
            int dimensionId,
            int chunkX,
            int chunkZ
    ) {
        LevelChunkSection[] sections = chunk.getSections();
        List<SectionPayload> payloads = new ArrayList<>(sections.length);
        BlockPos.MutableBlockPos pos = new BlockPos.MutableBlockPos();
        int baseBlockX = chunkX << 4;
        int baseBlockZ = chunkZ << 4;

        for (int secIdx = 0; secIdx < sections.length; secIdx++) {
            LevelChunkSection section = sections[secIdx];
            if (section == null || section.hasOnlyAir()) {
                continue;
            }
            int sectionY = chunk.getSectionYFromSectionIndex(secIdx);
            SectionPayload payload = encodeSection(
                    level,
                    blockColors,
                    section,
                    sectionY,
                    baseBlockX,
                    baseBlockZ,
                    pos
            );
            payloads.add(payload);
        }

        this.batchWriter.addChunk(dimensionId, chunkX, chunkZ, payloads);
    }

    private static SectionPayload encodeSection(
            ClientLevel level,
            BlockColors blockColors,
            LevelChunkSection section,
            int sectionY,
            int baseBlockX,
            int baseBlockZ,
            BlockPos.MutableBlockPos scratchPos
    ) {
        IdentityHashMap<BlockState, Integer> stateToPalette = new IdentityHashMap<>(16);
        List<VoxelMaterial> palette = new ArrayList<>(16);
        int[] indices = new int[ChunkBatchWriter.SECTION_VOLUME];
        byte[] lightLevels = new byte[ChunkBatchWriter.SECTION_VOLUME];
        int baseBlockY = sectionY << 4;

        for (int ly = 0; ly < 16; ly++) {
            int wy = baseBlockY + ly;
            for (int lz = 0; lz < 16; lz++) {
                int wz = baseBlockZ + lz;
                for (int lx = 0; lx < 16; lx++) {
                    int wx = baseBlockX + lx;
                    scratchPos.set(wx, wy, wz);
                    BlockState state = section.getBlockState(lx, ly, lz);
                    Integer palIdx = stateToPalette.get(state);
                    if (palIdx == null) {
                        VoxelMaterial mat = resolveMaterial(level, blockColors, state, scratchPos);
                        palIdx = palette.size();
                        palette.add(mat);
                        stateToPalette.put(state, palIdx);
                    }
                    int vIdx = (ly << 8) | (lz << 4) | lx;
                    indices[vIdx] = palIdx;
                    lightLevels[vIdx] = (byte) level.getBrightness(LightLayer.BLOCK, scratchPos);
                }
            }
        }

        byte[] packedLight = ChunkBatchWriter.packBlockLight(lightLevels);
        if (palette.size() == 1) {
            return SectionPayload.uniform(sectionY, palette.get(0), packedLight);
        }
        return SectionPayload.paletted(sectionY, palette, indices, packedLight);
    }

    private static VoxelMaterial resolveMaterial(
            ClientLevel level,
            BlockColors blockColors,
            BlockState state,
            BlockPos pos
    ) {
        if (state.isAir()) {
            return VoxelMaterial.AIR;
        }
        MapColor mapColor = state.getMapColor(level, pos);
        boolean isFluid = !state.getFluidState().isEmpty();
        if (mapColor == MapColor.NONE && !isFluid) {
            return VoxelMaterial.AIR;
        }

        int rgb = mapColor.col;
        int tint = blockColors.getColor(state, level, pos, 0);
        if (tint != -1 && (rgb == MapColor.GRASS.col || rgb == MapColor.PLANT.col || rgb == MapColor.WATER.col)) {
            rgb = tint & 0xFFFFFF;
        } else if (rgb == 0 && isFluid) {
            rgb = MapColor.WATER.col;
        }

        int emission = state.getLightEmission();
        if (isFluid) {
            int rgba = VoxelMaterial.fromRgb24(rgb, 210);
            return VoxelMaterial.fluid(rgba, emission);
        }
        int rgba = VoxelMaterial.fromRgb24(rgb, 255);
        return VoxelMaterial.solid(rgba, emission);
    }
}
