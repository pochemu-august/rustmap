package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Validated player spatial state returned by the native Rust core ({@code Rm3dPlayerInfo}).
 *
 * @param blockX      floored block X of the player's feet
 * @param blockY      floored block Y of the player's feet
 * @param blockZ      floored block Z of the player's feet
 * @param chunkX      chunk column X ({@code blockX >> 4})
 * @param chunkZ      chunk column Z ({@code blockZ >> 4})
 * @param regionX     region X ({@code chunkX >> 5})
 * @param regionZ     region Z ({@code chunkZ >> 5})
 * @param sectionY    vertical 16-block section index ({@code blockY >> 4})
 * @param facingId    cardinal direction id (0 = south, 1 = west, 2 = north, 3 = east)
 * @param dimensionId dimension id (0 = overworld, 1 = nether, 2 = end)
 * @param flags       bitmask of {@code FLAG_*} constants
 * @param updateCount monotonic (wrapping) count of valid updates on this context
 * @param yaw         normalised yaw in {@code [0, 360)}
 * @param pitch       clamped pitch in {@code [-90, 90]}
 */
public record PlayerInfo(
        int blockX,
        int blockY,
        int blockZ,
        int chunkX,
        int chunkZ,
        int regionX,
        int regionZ,
        int sectionY,
        int facingId,
        int dimensionId,
        int flags,
        long updateCount,
        float yaw,
        float pitch
) {
    /** Bit in {@link #flags()} set when the player is within the dimension's build height. */
    public static final int FLAG_IN_BUILD_RANGE = 1;

    /** Whether the player's feet are inside the dimension's build height range. */
    public boolean inBuildRange() {
        return (flags & FLAG_IN_BUILD_RANGE) != 0;
    }

    /** Human-readable cardinal facing name matching {@code map_core::Facing::name}. */
    public String facingName() {
        return switch (facingId) {
            case 0 -> "south";
            case 1 -> "west";
            case 2 -> "north";
            case 3 -> "east";
            default -> "unknown";
        };
    }
}
