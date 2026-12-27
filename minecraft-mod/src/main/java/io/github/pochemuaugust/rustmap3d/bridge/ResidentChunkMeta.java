package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Residency and invalidation metadata for a cached chunk in the native core ({@code Rm3dChunkMeta}).
 *
 * @param chunkX    chunk column X
 * @param chunkZ    chunk column Z
 * @param meshEpoch monotonic epoch incremented whenever this chunk or any cardinal neighbour changes
 */
public record ResidentChunkMeta(int chunkX, int chunkZ, long meshEpoch) {
    /** Packs {@code (chunkX, chunkZ)} into a single 64-bit map key. */
    public static long packPos(int chunkX, int chunkZ) {
        return ((long) chunkX << 32) | (chunkZ & 0xFFFF_FFFFL);
    }

    /** Packed 64-bit coordinate key for {@code (chunkX, chunkZ)}. */
    public long packedPos() {
        return packPos(chunkX, chunkZ);
    }
}
