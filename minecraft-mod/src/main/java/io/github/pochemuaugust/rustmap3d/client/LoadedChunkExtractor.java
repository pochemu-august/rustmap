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
import net.minecraft.client.color.block.BlockTintSource;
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
 * Event-driven, tick-budgeted loaded chunk extractor.
 *
 * <p>{@code ClientChunkEvents.CHUNK_LOAD} and {@code CHUNK_UNLOAD} feed {@link #onChunkLoad} and
 * {@link #onChunkUnload}, while {@link #tick} drains at most {@link #MAX_CHUNKS_PER_TICK} nearest
 * chunks per client tick so entering a world or flying fast never causes frame-time spikes.
 */
@Environment(EnvType.CLIENT)
public final class LoadedChunkExtractor {
    /** Strict per-tick extraction budget (4 chunks/tick = 80 chunks/sec at 20 TPS, &lt;0.5 ms/tick). */
    public static final int MAX_CHUNKS_PER_TICK = 4;
    /** Discovery radius (in chunks) scanned around the player for pre-loaded spawn chunks. */
    public static final int DISCOVERY_RADIUS = 8;
    /** Interval (in client ticks) between automatic re-snapshots of the player's current chunk. */
    private static final int ACTIVE_CHUNK_REFRESH_TICKS = 40;

    private final ChunkBatchWriter batchWriter = new ChunkBatchWriter(64 * 1024);
    private final Set<Long> pendingQueue = new HashSet<>();
    private final Set<Long> syncedLoaded = new HashSet<>();

    private String trackedDimensionKey = "";
    private int lastDiscoveryChunkX = Integer.MIN_VALUE;
    private int lastDiscoveryChunkZ = Integer.MIN_VALUE;
    private int tickCounter;

    /** Clears all queued and synced chunk markers (called on dimension switch or disconnect). */
    public void reset() {
        this.pendingQueue.clear();
        this.syncedLoaded.clear();
        this.batchWriter.reset();
        this.trackedDimensionKey = "";
        this.lastDiscoveryChunkX = Integer.MIN_VALUE;
        this.lastDiscoveryChunkZ = Integer.MIN_VALUE;
        this.tickCounter = 0;
    }

    /** Queues a newly loaded client chunk for background batch extraction. */
    public void onChunkLoad(ClientLevel level, LevelChunk chunk) {
        ensureSameDimension(level);
        long packed = chunk.getPos().pack();
        this.syncedLoaded.remove(packed);
        this.pendingQueue.add(packed);
    }

    /**
     * Handles client chunk unload: drops unextracted chunks from the pending queue while keeping
     * already-explored chunks cached in Rust so player builds stay overlaid over speculative
     * seed terrain.
     */
    public void onChunkUnload(ClientLevel level, LevelChunk chunk) {
        String dimKey = level.dimension().identifier().toString();
        long packed = chunk.getPos().pack();
        if (dimKey.equals(this.trackedDimensionKey)) {
            this.pendingQueue.remove(packed);
            this.syncedLoaded.remove(packed);
        }
    }

    /** Number of loaded chunks currently waiting in the extraction queue. */
    public int pendingCount() {
        return this.pendingQueue.size();
    }

    /**
     * Runs one tick-budgeted extraction pass (at most {@link #MAX_CHUNKS_PER_TICK} chunks).
     *
     * @return number of chunks ingested into the native core during this tick
     */
    public int tick(
            Minecraft client,
            ClientLevel level,
            NativeBridge bridge,
            int playerChunkX,
            int playerChunkZ
    ) {
        ensureSameDimension(level);
        int dimId = resolveDimensionId(bridge, this.trackedDimensionKey);

        // When entering a world or crossing into a new chunk, discover any already-loaded chunks
        // within DISCOVERY_RADIUS that may have loaded before the listener attached.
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

        while (this.batchWriter.chunkCount() < MAX_CHUNKS_PER_TICK && !this.pendingQueue.isEmpty()) {
            long nearest = popNearestPending(playerChunkX, playerChunkZ);
            int cx = ChunkPos.getX(nearest);
            int cz = ChunkPos.getZ(nearest);
            LevelChunk chunk = chunkSource.getChunk(cx, cz, ChunkStatus.FULL, false);
            if (chunk == null) {
                this.syncedLoaded.remove(nearest);
                continue;
            }
            encodeLoadedChunk(level, blockColors, chunk, dimId, cx, cz);
            this.syncedLoaded.add(nearest);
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
        boolean isFluid = !state.getFluidState().isEmpty();
        // Ignore decorative non-full blocks (tall grass, flowers, ferns, saplings, bushes, torches,
        // carpets, snow layers) so surface terrain stays clean without "green spikes".
        if (!isFluid && !state.isCollisionShapeFullBlock(level, pos)) {
            return VoxelMaterial.AIR;
        }
        MapColor mapColor = state.getMapColor(level, pos);
        if (mapColor == MapColor.NONE && !isFluid) {
            return VoxelMaterial.AIR;
        }

        int rgb = mapColor.col;
        BlockTintSource tintSource = blockColors.getTintSource(state, 0);
        if (tintSource != null
                && (rgb == MapColor.GRASS.col || rgb == MapColor.PLANT.col || rgb == MapColor.WATER.col)) {
            int tint = tintSource.colorInWorld(state, level, pos);
            if (tint != -1) {
                rgb = tint & 0xFFFFFF;
            }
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
