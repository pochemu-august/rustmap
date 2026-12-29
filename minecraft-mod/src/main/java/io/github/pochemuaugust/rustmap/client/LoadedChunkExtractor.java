package io.github.pochemuaugust.rustmap.client;

import io.github.pochemuaugust.rustmap.bridge.ChunkBatchWriter;
import io.github.pochemuaugust.rustmap.bridge.ChunkBatchWriter.SectionPayload;
import io.github.pochemuaugust.rustmap.bridge.NativeBridge;
import io.github.pochemuaugust.rustmap.bridge.VoxelMaterial;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.client.Minecraft;
import net.minecraft.client.color.block.BlockColors;
import net.minecraft.client.color.block.BlockTintSource;
import net.minecraft.client.multiplayer.ClientChunkCache;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.material.MapColor;

/**
 * Event-driven, tick-budgeted loaded chunk extractor with Xaero-style surface fidelity:
 * preserves snow layers, ice, fluids, and accurate per-block biome tinting across biome borders
 * while filtering out decorative non-full blocks (tall grass, flowers, ferns, torches).
 */
@Environment(EnvType.CLIENT)
public final class LoadedChunkExtractor {
    /** Default per-tick extraction budget (8 chunks/tick = 160 chunks/sec at 20 TPS). */
    public static final int MAX_CHUNKS_PER_TICK = 8;
    /** Discovery radius (in chunks) scanned around the player for pre-loaded spawn chunks. */
    public static final int DISCOVERY_RADIUS = 10;
    /** Interval (in client ticks) between automatic re-snapshots of the player's current chunk. */
    private static final int ACTIVE_CHUNK_REFRESH_TICKS = 100;

    private final ChunkBatchWriter batchWriter = new ChunkBatchWriter(96 * 1024);
    private final ChunkBatchWriter singleChunkWriter = new ChunkBatchWriter(16 * 1024);
    private final Set<Long> pendingQueue = new HashSet<>();
    private final Set<Long> syncedLoaded = new HashSet<>();

    private String trackedDimensionKey = "";
    private int lastDiscoveryChunkX = Integer.MIN_VALUE;
    private int lastDiscoveryChunkZ = Integer.MIN_VALUE;
    private int tickCounter;

    public void reset() {
        this.pendingQueue.clear();
        this.syncedLoaded.clear();
        this.batchWriter.reset();
        this.trackedDimensionKey = "";
        this.lastDiscoveryChunkX = Integer.MIN_VALUE;
        this.lastDiscoveryChunkZ = Integer.MIN_VALUE;
        this.tickCounter = 0;
    }

    public void onChunkLoad(ClientLevel level, LevelChunk chunk) {
        ensureSameDimension(level);
        int cx = chunk.getPos().x();
        int cz = chunk.getPos().z();
        long packed = chunk.getPos().pack();
        this.syncedLoaded.remove(packed);
        this.pendingQueue.add(packed);
        // Re-queue orthogonal neighbors if they were waiting for this chunk to complete 5x5 biome blend.
        queueIfNotSynced(cx - 1, cz);
        queueIfNotSynced(cx + 1, cz);
        queueIfNotSynced(cx, cz - 1);
        queueIfNotSynced(cx, cz + 1);
    }

    private void queueIfNotSynced(int cx, int cz) {
        long p = ChunkPos.pack(cx, cz);
        if (!this.syncedLoaded.contains(p)) {
            this.pendingQueue.add(p);
        }
    }

    public void onChunkUnload(ClientLevel level, LevelChunk chunk) {
        String dimKey = level.dimension().identifier().toString();
        long packed = chunk.getPos().pack();
        if (dimKey.equals(this.trackedDimensionKey)) {
            this.pendingQueue.remove(packed);
            this.syncedLoaded.remove(packed);
        }
    }

    public int pendingCount() {
        return this.pendingQueue.size();
    }

    public int tick(
            Minecraft client,
            ClientLevel level,
            NativeBridge bridge,
            WorldMapDiskStorage diskStorage,
            int playerChunkX,
            int playerChunkZ,
            int maxChunksThisTick
    ) {
        ensureSameDimension(level);
        int dimId = resolveDimensionId(bridge, this.trackedDimensionKey);

        if (playerChunkX != this.lastDiscoveryChunkX || playerChunkZ != this.lastDiscoveryChunkZ) {
            this.lastDiscoveryChunkX = playerChunkX;
            this.lastDiscoveryChunkZ = playerChunkZ;
            discoverLoadedNeighborhood(level.getChunkSource(), playerChunkX, playerChunkZ);
        }

        this.tickCounter++;
        if (this.tickCounter >= ACTIVE_CHUNK_REFRESH_TICKS) {
            this.tickCounter = 0;
            this.pendingQueue.add(ChunkPos.pack(playerChunkX, playerChunkZ));
        }

        if (this.pendingQueue.isEmpty()) {
            return 0;
        }

        ClientChunkCache chunkSource = level.getChunkSource();
        BlockColors blockColors = client.getBlockColors();
        this.batchWriter.reset();

        int budget = Math.max(1, maxChunksThisTick);
        int attempts = 0;
        int maxAttempts = Math.min(this.pendingQueue.size(), budget * 4);
        List<Long> deferred = null;

        while (this.batchWriter.chunkCount() < budget
                && !this.pendingQueue.isEmpty()
                && attempts < maxAttempts) {
            attempts++;
            long nearest = popNearestPending(playerChunkX, playerChunkZ);
            int cx = ChunkPos.getX(nearest);
            int cz = ChunkPos.getZ(nearest);
            LevelChunk chunk = chunkSource.getChunk(cx, cz, ChunkStatus.FULL, false);
            if (chunk == null) {
                this.syncedLoaded.remove(nearest);
                continue;
            }
            // Wait until all 4 orthogonal neighbors are loaded so Minecraft's 5x5 biome blend
            // produces seamless colors with zero 16-block chunk-border stripes.
            if (!hasOrthogonalNeighbors(chunkSource, cx, cz)) {
                if (deferred == null) {
                    deferred = new ArrayList<>();
                }
                deferred.add(nearest);
                continue;
            }
            encodeLoadedChunk(level, blockColors, chunk, dimId, this.trackedDimensionKey, cx, cz, diskStorage);
            this.syncedLoaded.add(nearest);
        }

        if (deferred != null) {
            this.pendingQueue.addAll(deferred);
        }

        if (this.batchWriter.chunkCount() == 0) {
            return 0;
        }
        return bridge.ingestChunks(this.batchWriter.toByteArray());
    }

    private void ensureSameDimension(ClientLevel level) {
        String key = level.dimension().identifier().toString();
        if (!key.equals(this.trackedDimensionKey)) {
            this.pendingQueue.clear();
            this.syncedLoaded.clear();
            this.trackedDimensionKey = key;
            this.lastDiscoveryChunkX = Integer.MIN_VALUE;
            this.lastDiscoveryChunkZ = Integer.MIN_VALUE;
            this.tickCounter = 0;
        }
    }

    private void discoverLoadedNeighborhood(ClientChunkCache source, int centerX, int centerZ) {
        for (int dz = -DISCOVERY_RADIUS; dz <= DISCOVERY_RADIUS; dz++) {
            for (int dx = -DISCOVERY_RADIUS; dx <= DISCOVERY_RADIUS; dx++) {
                int cx = centerX + dx;
                int cz = centerZ + dz;
                long packed = ChunkPos.pack(cx, cz);
                if (this.syncedLoaded.contains(packed) || this.pendingQueue.contains(packed)) {
                    continue;
                }
                if (source.getChunk(cx, cz, ChunkStatus.FULL, false) != null) {
                    this.pendingQueue.add(packed);
                }
            }
        }
    }

    private static boolean hasOrthogonalNeighbors(ClientChunkCache source, int cx, int cz) {
        return source.getChunk(cx - 1, cz, ChunkStatus.FULL, false) != null
                && source.getChunk(cx + 1, cz, ChunkStatus.FULL, false) != null
                && source.getChunk(cx, cz - 1, ChunkStatus.FULL, false) != null
                && source.getChunk(cx, cz + 1, ChunkStatus.FULL, false) != null;
    }

    private long popNearestPending(int centerX, int centerZ) {
        long bestPacked = 0L;
        long bestDistSq = Long.MAX_VALUE;
        boolean found = false;
        for (long candidate : this.pendingQueue) {
            long dx = (long) ChunkPos.getX(candidate) - centerX;
            long dz = (long) ChunkPos.getZ(candidate) - centerZ;
            long distSq = dx * dx + dz * dz;
            if (!found || distSq < bestDistSq) {
                bestDistSq = distSq;
                bestPacked = candidate;
                found = true;
            }
        }
        this.pendingQueue.remove(bestPacked);
        return bestPacked;
    }

    static int resolveDimensionId(NativeBridge bridge, String dimKey) {
        int id = bridge.dimensionFromKey(dimKey);
        return id >= 0 ? id : 0;
    }

    private void encodeLoadedChunk(
            ClientLevel level,
            BlockColors blockColors,
            LevelChunk chunk,
            int dimensionId,
            String dimKey,
            int chunkX,
            int chunkZ,
            WorldMapDiskStorage diskStorage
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
        if (diskStorage != null && diskStorage.isOpen()) {
            this.singleChunkWriter.reset();
            this.singleChunkWriter.addChunk(dimensionId, chunkX, chunkZ, payloads);
            diskStorage.recordChunk(dimKey, chunkX, chunkZ, this.singleChunkWriter.toByteArray());
        }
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
        // Key palette by packed (rgba, flags, emission) so per-block biome tinting (grass, leaves,
        // water) is exact across biome boundaries without square color-bleed artifacts.
        HashMap<Long, Integer> materialToPalette = new HashMap<>(32);
        List<VoxelMaterial> palette = new ArrayList<>(32);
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
                    VoxelMaterial mat = resolveMaterial(level, blockColors, state, scratchPos);
                    long matKey = packMaterialKey(mat);
                    Integer palIdx = materialToPalette.get(matKey);
                    if (palIdx == null) {
                        palIdx = palette.size();
                        palette.add(mat);
                        materialToPalette.put(matKey, palIdx);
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

    private static long packMaterialKey(VoxelMaterial mat) {
        return (Integer.toUnsignedLong(mat.rgba()) << 16)
                | ((mat.flags() & 0xFFL) << 8)
                | (mat.emission() & 0xFFL);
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

        // Preserve snow layers (1-layer snow cover in snowy biomes!) so cold biomes stay snowy white
        // like in Xaero's World Map instead of showing green grass underneath.
        if (state.is(Blocks.SNOW) || state.is(Blocks.SNOW_BLOCK) || state.is(Blocks.POWDER_SNOW)) {
            return VoxelMaterial.solid(VoxelMaterial.fromRgb24(0xEEF5FA, 255), 0);
        }

        // Crisp natural ice tones for frozen rivers & oceans.
        if (state.is(Blocks.ICE) || state.is(Blocks.FROSTED_ICE)) {
            return VoxelMaterial.solid(VoxelMaterial.fromRgb24(0x9BC4EE, 255), 0);
        }
        if (state.is(Blocks.PACKED_ICE) || state.is(Blocks.BLUE_ICE)) {
            return VoxelMaterial.solid(VoxelMaterial.fromRgb24(0x88B4E8, 255), 0);
        }

        boolean isFluid = !state.getFluidState().isEmpty();
        // Keep full solid blocks, fluids, paths/farmland, and slabs/stairs for crisp village roofs
        // & roads, while skipping decorative grass, flowers, ferns, saplings, bushes, torches.
        if (!isFluid && !state.isCollisionShapeFullBlock(level, pos)) {
            if (!state.is(Blocks.DIRT_PATH) && !state.is(Blocks.FARMLAND)) {
                return VoxelMaterial.AIR;
            }
        }

        MapColor mapColor = state.getMapColor(level, pos);
        if (mapColor == MapColor.NONE && !isFluid) {
            return VoxelMaterial.AIR;
        }

        int rgb = mapColor.col;
        if (isFluid) {
            if (state.is(Blocks.LAVA)) {
                return VoxelMaterial.fluid(VoxelMaterial.fromRgb24(0xE85C1C, 255), 15);
            }
            // Natural biome-tinted water (softened like Xaero's World Map, not harsh neon blue).
            BlockTintSource waterTint = blockColors.getTintSource(state, 0);
            int waterRgb = 0x356EC6;
            if (waterTint != null) {
                int tint = waterTint.colorInWorld(state, level, pos);
                if (tint != -1) {
                    waterRgb = blendRgb(tint & 0xFFFFFF, 0x2A5EB2, 0.35);
                }
            }
            return VoxelMaterial.fluid(VoxelMaterial.fromRgb24(waterRgb, 235), state.getLightEmission());
        }

        BlockTintSource tintSource = blockColors.getTintSource(state, 0);
        if (tintSource != null
                && (rgb == MapColor.GRASS.col || rgb == MapColor.PLANT.col)) {
            int tint = tintSource.colorInWorld(state, level, pos);
            if (tint != -1) {
                rgb = tint & 0xFFFFFF;
                // Slightly darken foliage/leaves relative to grass for Xaero-style tree depth.
                if (rgb == (tint & 0xFFFFFF) && mapColor == MapColor.PLANT) {
                    rgb = darkenRgb(rgb, 0.78);
                }
            }
        }

        int rgba = VoxelMaterial.fromRgb24(rgb, 255);
        return VoxelMaterial.solid(rgba, state.getLightEmission());
    }

    private static int blendRgb(int a, int b, double t) {
        int ar = (a >> 16) & 0xFF;
        int ag = (a >> 8) & 0xFF;
        int ab = a & 0xFF;
        int br = (b >> 16) & 0xFF;
        int bg = (b >> 8) & 0xFF;
        int bb = b & 0xFF;
        int r = (int) Math.round(ar + (br - ar) * t);
        int g = (int) Math.round(ag + (bg - ag) * t);
        int bl = (int) Math.round(ab + (bb - ab) * t);
        return (r << 16) | (g << 8) | bl;
    }

    private static int darkenRgb(int rgb, double factor) {
        int r = (int) Math.round(((rgb >> 16) & 0xFF) * factor);
        int g = (int) Math.round(((rgb >> 8) & 0xFF) * factor);
        int b = (int) Math.round((rgb & 0xFF) * factor);
        return (r << 16) | (g << 8) | b;
    }
}
