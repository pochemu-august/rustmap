package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Visual and lighting attributes of a palette entry in the {@code RM3B} binary chunk wire format.
 *
 * @param rgba     colour packed in little-endian {@code [R, G, B, A]} byte order
 * @param flags    bitmask of {@link #MAT_VISIBLE} and {@link #MAT_FLUID}
 * @param emission intrinsic block light emission ({@code 0..15})
 */
public record VoxelMaterial(int rgba, byte flags, byte emission) {
    /** Flag bit indicating that the voxel is visible on the 3D map. */
    public static final byte MAT_VISIBLE = 0x01;
    /** Flag bit indicating that the voxel is a fluid (water or lava). */
    public static final byte MAT_FLUID = 0x02;

    /** Invisible air palette entry. */
    public static final VoxelMaterial AIR = new VoxelMaterial(0, (byte) 0, (byte) 0);

    /** Packs 8-bit {@code R, G, B, A} components matching {@code map_mesh::pack_rgba}. */
    public static int packRgba(int r, int g, int b, int a) {
        return ((a & 0xFF) << 24)
                | ((b & 0xFF) << 16)
                | ((g & 0xFF) << 8)
                | (r & 0xFF);
    }

    /** Converts a Minecraft {@code 0xRRGGBB} integer and alpha {@code 0..255} into packed RGBA8. */
    public static int fromRgb24(int rgb24, int alpha) {
        int r = (rgb24 >>> 16) & 0xFF;
        int g = (rgb24 >>> 8) & 0xFF;
        int b = rgb24 & 0xFF;
        return packRgba(r, g, b, alpha);
    }

    /** Creates an opaque solid material. */
    public static VoxelMaterial solid(int rgba, int emission) {
        return new VoxelMaterial(rgba, MAT_VISIBLE, clampLight(emission));
    }

    /** Creates a visible fluid material. */
    public static VoxelMaterial fluid(int rgba, int emission) {
        return new VoxelMaterial(rgba, (byte) (MAT_VISIBLE | MAT_FLUID), clampLight(emission));
    }

    private static byte clampLight(int emission) {
        return (byte) Math.max(0, Math.min(15, emission));
    }
}
