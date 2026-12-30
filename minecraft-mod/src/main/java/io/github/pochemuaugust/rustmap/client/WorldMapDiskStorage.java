package io.github.pochemuaugust.rustmap.client;

import io.github.pochemuaugust.rustmap.client.RustMapClient.DeathPoint;
import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.stream.Stream;
import java.util.zip.GZIPInputStream;
import java.util.zip.GZIPOutputStream;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.minecraft.world.level.ChunkPos;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Persistent Xaero-style per-world, per-dimension region disk cache for explored chunks and death
 * points. Chunks are grouped into 32x32-chunk gzipped region files ({@code r.<rx>.<rz>.rmr}) under
 * {@code <gameDir>/rustmap/worlds/<worldId>/<dimension>/} and saved/loaded asynchronously so
 * world join and exploration never stall the client thread.
 */
@Environment(EnvType.CLIENT)
public final class WorldMapDiskStorage {
    private static final Logger LOGGER = LoggerFactory.getLogger(RustMapClient.MOD_ID);
    private static final int REGION_MAGIC = 0x524D5231; // "RMR1"

    /** Restored per-world metadata loaded on world join. */
    public record WorldSessionData(List<DeathPoint> deaths, List<Waypoint> waypoints) {
    }

    private record RegionKey(String dimFolder, int rx, int rz) {
    }

    private final ExecutorService ioExecutor = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "RustMap-DiskIO");
        t.setDaemon(true);
        return t;
    });

    private final ConcurrentHashMap<RegionKey, Map<Long, byte[]>> pendingRegions = new ConcurrentHashMap<>();
    private final Set<RegionKey> dirtyRegions = ConcurrentHashMap.newKeySet();
    private final ConcurrentLinkedQueue<byte[]> loadedChunkQueue = new ConcurrentLinkedQueue<>();

    private volatile Path currentWorldDir;
    private volatile int sessionGeneration;
    private long lastFlushNanos;

    public boolean isOpen() {
        return this.currentWorldDir != null;
    }

    /**
     * Opens storage for a world, loads persisted death points &amp; waypoints synchronously, and
     * queues asynchronous loading of all saved region files into {@link #drainLoadedChunks}.
     */
    public WorldSessionData openWorld(Path gameDir, String worldId) {
        Path dir = gameDir.resolve("rustmap").resolve("worlds").resolve(sanitize(worldId));
        this.currentWorldDir = dir;
        this.sessionGeneration++;
        int gen = this.sessionGeneration;
        this.loadedChunkQueue.clear();
        this.pendingRegions.clear();
        this.dirtyRegions.clear();
        this.lastFlushNanos = System.nanoTime();

        try {
            Files.createDirectories(dir);
        } catch (IOException e) {
            LOGGER.warn("Failed to create RustMap world cache directory {}", dir, e);
            return new WorldSessionData(List.of(), List.of());
        }

        List<DeathPoint> deaths = loadDeaths(dir);
        List<Waypoint> waypoints = loadWaypoints(dir);

        // Load all region files on the background IO thread.
        this.ioExecutor.submit(() -> loadAllRegionsAsync(dir, gen));
        return new WorldSessionData(deaths, waypoints);
    }

    /** Queues a newly extracted single-chunk native batch payload for persistent region storage. */
    public void recordChunk(String dimKey, int chunkX, int chunkZ, byte[] singleChunkPayload) {
        if (this.currentWorldDir == null || singleChunkPayload == null || singleChunkPayload.length == 0) {
            return;
        }
        String dimFolder = sanitizeDimension(dimKey);
        RegionKey key = new RegionKey(dimFolder, chunkX >> 5, chunkZ >> 5);
        long packed = ChunkPos.pack(chunkX, chunkZ);
        Map<Long, byte[]> region = this.pendingRegions.computeIfAbsent(key, k -> new ConcurrentHashMap<>());
        region.put(packed, singleChunkPayload);
        this.dirtyRegions.add(key);
    }

    /** Periodically flushes dirty regions to disk on the background IO thread. */
    public void tickFlushIfDue() {
        Path dir = this.currentWorldDir;
        if (dir == null || this.dirtyRegions.isEmpty()) {
            return;
        }
        long now = System.nanoTime();
        if (now - this.lastFlushNanos < 30_000_000_000L) {
            return;
        }
        this.lastFlushNanos = now;
        submitFlush(dir);
    }

    /** Drains up to {@code maxCount} restored chunk payloads per client tick. */
    public List<byte[]> drainLoadedChunks(int maxCount) {
        if (this.loadedChunkQueue.isEmpty() || maxCount <= 0) {
            return List.of();
        }
        int limit = Math.min(maxCount, 64);
        List<byte[]> batch = new ArrayList<>(limit);
        while (batch.size() < limit) {
            byte[] next = this.loadedChunkQueue.poll();
            if (next == null) {
                break;
            }
            batch.add(next);
        }
        return batch;
    }

    /** Persists death points asynchronously. */
    public void saveDeaths(List<DeathPoint> deaths) {
        Path dir = this.currentWorldDir;
        if (dir == null) {
            return;
        }
        List<DeathPoint> copy = List.copyOf(deaths);
        this.ioExecutor.submit(() -> writeDeathsFile(dir, copy));
    }

    /** Persists user waypoints asynchronously. */
    public void saveWaypoints(List<Waypoint> waypoints) {
        Path dir = this.currentWorldDir;
        if (dir == null) {
            return;
        }
        List<Waypoint> copy = List.copyOf(waypoints);
        this.ioExecutor.submit(() -> writeWaypointsFile(dir, copy));
    }

    /** Flushes all dirty regions and closes the current world session. */
    public void flushAndCloseWorld() {
        Path dir = this.currentWorldDir;
        this.sessionGeneration++;
        this.currentWorldDir = null;
        this.loadedChunkQueue.clear();
        if (dir != null && !this.dirtyRegions.isEmpty()) {
            Future<?> f = submitFlush(dir);
            try {
                f.get(3, TimeUnit.SECONDS);
            } catch (Exception e) {
                LOGGER.warn("Timed out flushing RustMap disk cache on disconnect", e);
            }
        }
        this.pendingRegions.clear();
        this.dirtyRegions.clear();
    }

    public void shutdown() {
        flushAndCloseWorld();
        this.ioExecutor.shutdown();
        try {
            if (!this.ioExecutor.awaitTermination(3, TimeUnit.SECONDS)) {
                this.ioExecutor.shutdownNow();
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            this.ioExecutor.shutdownNow();
        }
    }

    private Future<?> submitFlush(Path worldDir) {
        List<RegionKey> toFlush = new ArrayList<>(this.dirtyRegions);
        this.dirtyRegions.removeAll(toFlush);
        Map<RegionKey, Map<Long, byte[]>> snapshot = new HashMap<>(toFlush.size());
        for (RegionKey key : toFlush) {
            Map<Long, byte[]> region = this.pendingRegions.remove(key);
            if (region != null && !region.isEmpty()) {
                snapshot.put(key, new HashMap<>(region));
            }
        }
        return this.ioExecutor.submit(() -> {
            for (Map.Entry<RegionKey, Map<Long, byte[]>> entry : snapshot.entrySet()) {
                mergeAndWriteRegion(worldDir, entry.getKey(), entry.getValue());
            }
        });
    }

    private void loadAllRegionsAsync(Path worldDir, int expectedGen) {
        int loadedRegions = 0;
        int loadedChunks = 0;
        try (Stream<Path> dims = Files.list(worldDir)) {
            List<Path> dimDirs = dims.filter(Files::isDirectory).toList();
            for (Path dimDir : dimDirs) {
                if (this.sessionGeneration != expectedGen) {
                    return;
                }
                try (Stream<Path> files = Files.list(dimDir)) {
                    List<Path> regionFiles = files
                            .filter(p -> p.getFileName().toString().endsWith(".rmr"))
                            .toList();
                    for (Path file : regionFiles) {
                        if (this.sessionGeneration != expectedGen) {
                            return;
                        }
                        Map<Long, byte[]> chunks = readRegionFile(file);
                        if (!chunks.isEmpty()) {
                            loadedRegions++;
                            for (byte[] payload : chunks.values()) {
                                this.loadedChunkQueue.add(payload);
                                loadedChunks++;
                            }
                        }
                    }
                }
            }
        } catch (IOException e) {
            LOGGER.warn("Failed to scan RustMap region cache under {}", worldDir, e);
        }
        if (loadedChunks > 0) {
            LOGGER.info(
                    "Restored {} explored chunks from {} cached regions in {}",
                    loadedChunks,
                    loadedRegions,
                    worldDir.getFileName()
            );
        }
    }

    private static void mergeAndWriteRegion(
            Path worldDir,
            RegionKey key,
            Map<Long, byte[]> incoming
    ) {
        Path dimDir = worldDir.resolve(key.dimFolder());
        Path file = dimDir.resolve("r." + key.rx() + "." + key.rz() + ".rmr");
        try {
            Files.createDirectories(dimDir);
            Map<Long, byte[]> merged = Files.exists(file) ? readRegionFile(file) : new HashMap<>();
            merged.putAll(incoming);

            Path tmp = dimDir.resolve("r." + key.rx() + "." + key.rz() + ".rmr.tmp");
            try (DataOutputStream out = new DataOutputStream(
                    new GZIPOutputStream(new BufferedOutputStream(Files.newOutputStream(tmp))))) {
                out.writeInt(REGION_MAGIC);
                out.writeInt(merged.size());
                for (Map.Entry<Long, byte[]> e : merged.entrySet()) {
                    long packed = e.getKey();
                    byte[] payload = e.getValue();
                    out.writeInt(ChunkPos.getX(packed));
                    out.writeInt(ChunkPos.getZ(packed));
                    out.writeInt(payload.length);
                    out.write(payload);
                }
            }
            Files.move(tmp, file, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (IOException e) {
            // Fallback without ATOMIC_MOVE on filesystems that do not support it.
            try {
                Path tmp = dimDir.resolve("r." + key.rx() + "." + key.rz() + ".rmr.tmp");
                if (Files.exists(tmp)) {
                    Files.move(tmp, file, StandardCopyOption.REPLACE_EXISTING);
                }
            } catch (IOException ex) {
                LOGGER.warn("Failed to save region file {}", file, ex);
            }
        }
    }

    private static Map<Long, byte[]> readRegionFile(Path file) {
        Map<Long, byte[]> result = new HashMap<>();
        try (DataInputStream in = new DataInputStream(
                new GZIPInputStream(new BufferedInputStream(Files.newInputStream(file))))) {
            int magic = in.readInt();
            if (magic != REGION_MAGIC) {
                return result;
            }
            int count = in.readInt();
            if (count < 0 || count > 1024) {
                return result;
            }
            for (int i = 0; i < count; i++) {
                int cx = in.readInt();
                int cz = in.readInt();
                int len = in.readInt();
                if (len <= 0 || len > 64 * 1024) {
                    break;
                }
                byte[] payload = in.readNBytes(len);
                if (payload.length != len) {
                    break;
                }
                result.put(ChunkPos.pack(cx, cz), payload);
            }
        } catch (IOException e) {
            LOGGER.debug("Skipping unreadable region file {}", file, e);
        }
        return result;
    }

    private static List<DeathPoint> loadDeaths(Path worldDir) {
        Path file = worldDir.resolve("deaths.txt");
        if (!Files.exists(file)) {
            return List.of();
        }
        List<DeathPoint> list = new ArrayList<>();
        try {
            if (Files.size(file) > 1024 * 1024) {
                return List.of();
            }
            for (String line : Files.readAllLines(file, StandardCharsets.UTF_8)) {
                if (list.size() >= 64) {
                    break;
                }
                String[] parts = line.split(";");
                if (parts.length == 4 && !parts[0].isBlank()) {
                    try {
                        list.add(new DeathPoint(
                                parts[0],
                                Integer.parseInt(parts[1].trim()),
                                Integer.parseInt(parts[2].trim()),
                                Integer.parseInt(parts[3].trim())
                        ));
                    } catch (NumberFormatException ignored) {
                        // Skip malformed line without losing remaining valid entries.
                    }
                }
            }
        } catch (IOException e) {
            LOGGER.debug("Failed to read death waypoints from {}", file, e);
        }
        return list;
    }

    private static void writeDeathsFile(Path worldDir, List<DeathPoint> deaths) {
        Path file = worldDir.resolve("deaths.txt");
        StringBuilder sb = new StringBuilder();
        for (DeathPoint dp : deaths) {
            sb.append(dp.dimensionKey()).append(';')
                    .append(dp.x()).append(';')
                    .append(dp.y()).append(';')
                    .append(dp.z()).append('\n');
        }
        try {
            Files.writeString(file, sb.toString(), StandardCharsets.UTF_8);
        } catch (IOException e) {
            LOGGER.warn("Failed to save death waypoints to {}", file, e);
        }
    }

    private static List<Waypoint> loadWaypoints(Path worldDir) {
        Path file = worldDir.resolve("waypoints.txt");
        if (!Files.exists(file)) {
            return List.of();
        }
        List<Waypoint> list = new ArrayList<>();
        try {
            if (Files.size(file) > 2 * 1024 * 1024) {
                return List.of();
            }
            for (String line : Files.readAllLines(file, StandardCharsets.UTF_8)) {
                if (list.size() >= 512) {
                    break;
                }
                String[] p = line.split("\t", -1);
                if (p.length == 9 && !p[0].isBlank() && !p[2].isBlank()) {
                    try {
                        int safeIcon = Math.max(0, Math.min(7, Integer.parseInt(p[7].trim())));
                        list.add(new Waypoint(
                                p[0],
                                p[1].isBlank() ? "Waypoint" : p[1],
                                p[2],
                                Integer.parseInt(p[3].trim()),
                                Integer.parseInt(p[4].trim()),
                                Integer.parseInt(p[5].trim()),
                                Integer.parseUnsignedInt(p[6].trim(), 16),
                                safeIcon,
                                Boolean.parseBoolean(p[8].trim())
                        ));
                    } catch (NumberFormatException ignored) {
                        // Skip malformed line without losing remaining valid waypoints.
                    }
                }
            }
        } catch (IOException e) {
            LOGGER.debug("Failed to read waypoints from {}", file, e);
        }
        return list;
    }

    private static void writeWaypointsFile(Path worldDir, List<Waypoint> waypoints) {
        Path file = worldDir.resolve("waypoints.txt");
        StringBuilder sb = new StringBuilder();
        for (Waypoint wp : waypoints) {
            String safeName = wp.name().replace('\t', ' ').replace('\n', ' ').replace('\r', ' ');
            sb.append(wp.id()).append('\t')
                    .append(safeName).append('\t')
                    .append(wp.dimensionKey()).append('\t')
                    .append(wp.x()).append('\t')
                    .append(wp.y()).append('\t')
                    .append(wp.z()).append('\t')
                    .append(Integer.toHexString(wp.color())).append('\t')
                    .append(wp.iconIndex()).append('\t')
                    .append(wp.visible()).append('\n');
        }
        try {
            Files.writeString(file, sb.toString(), StandardCharsets.UTF_8);
        } catch (IOException e) {
            LOGGER.warn("Failed to save waypoints to {}", file, e);
        }
    }

    private static String sanitizeDimension(String dimKey) {
        return sanitize(dimKey.replace("minecraft:", ""));
    }

    static String sanitize(String raw) {
        if (raw == null || raw.isBlank()) {
            return "default";
        }
        int limit = Math.min(raw.length(), 96);
        StringBuilder sb = new StringBuilder(limit);
        for (int i = 0; i < limit; i++) {
            char c = raw.charAt(i);
            if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9') || c == '_' || c == '-') {
                sb.append(c);
            } else {
                sb.append('_');
            }
        }
        String cleaned = sb.toString();
        String upper = cleaned.toUpperCase(java.util.Locale.ROOT);
        if (upper.equals("CON") || upper.equals("PRN") || upper.equals("AUX") || upper.equals("NUL")
                || (upper.length() == 4
                        && (upper.startsWith("COM") || upper.startsWith("LPT"))
                        && Character.isDigit(upper.charAt(3)))) {
            return "w_" + cleaned;
        }
        return cleaned;
    }
}
