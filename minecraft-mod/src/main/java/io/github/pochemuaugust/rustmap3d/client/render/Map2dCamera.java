package io.github.pochemuaugust.rustmap3d.client.render;

/**
 * Pure 2D top-down camera for the infinite seed-map atlas across {@code ±30,000,000} blocks.
 *
 * <p>Supports smooth exponential zoom from individual block detail ({@code 0.25} blocks/pixel)
 * out to multi-ten-thousand-block continental overviews ({@code 96.0} blocks/pixel).
 */
public final class Map2dCamera {
    public static final double WORLD_LIMIT = 30_000_000.0;
    public static final double MIN_BLOCKS_PER_PIXEL = 0.25;
    public static final double MAX_BLOCKS_PER_PIXEL = 96.0;
    public static final double DEFAULT_BLOCKS_PER_PIXEL = 4.0;

    private double centerX;
    private double centerZ;
    private double blocksPerPixel = DEFAULT_BLOCKS_PER_PIXEL;

    /** Centers the 2D atlas on world coordinates {@code (worldX, worldZ)}. */
    public void centerOn(double worldX, double worldZ) {
        if (!Double.isFinite(worldX) || !Double.isFinite(worldZ)) {
            return;
        }
        this.centerX = clampWorld(worldX);
        this.centerZ = clampWorld(worldZ);
    }

    /** Resets zoom scale to the default regional overview ({@code 4.0} blocks/pixel). */
    public void resetZoom() {
        this.blocksPerPixel = DEFAULT_BLOCKS_PER_PIXEL;
    }

    /** Pans the map center by screen-pixel drag deltas. */
    public void panScreenDrag(double dragPixelsX, double dragPixelsY) {
        if (!Double.isFinite(dragPixelsX) || !Double.isFinite(dragPixelsY)) {
            return;
        }
        this.centerX = clampWorld(this.centerX - dragPixelsX * this.blocksPerPixel);
        this.centerZ = clampWorld(this.centerZ - dragPixelsY * this.blocksPerPixel);
    }

    /** Pans the map center directly in world blocks (North = {@code -Z}, East = {@code +X}). */
    public void panBlocks(double deltaX, double deltaZ) {
        if (!Double.isFinite(deltaX) || !Double.isFinite(deltaZ)) {
            return;
        }
        this.centerX = clampWorld(this.centerX + deltaX);
        this.centerZ = clampWorld(this.centerZ + deltaZ);
    }

    /**
     * Exponentially zooms in ({@code scrollDelta > 0}) or out ({@code scrollDelta < 0}) while
     * keeping the world point under the cursor anchored if desired.
     */
    public void zoom(double scrollDelta) {
        if (!Double.isFinite(scrollDelta) || scrollDelta == 0.0) {
            return;
        }
        double factor = Math.pow(0.84, scrollDelta);
        this.blocksPerPixel = clampScale(this.blocksPerPixel * factor);
    }

    /** Converts a GUI pixel X coordinate to the corresponding world block X coordinate. */
    public int screenToBlockX(double mouseX, int guiWidth) {
        double wx = this.centerX + (mouseX - guiWidth * 0.5) * this.blocksPerPixel;
        return (int) Math.floor(clampWorld(wx));
    }

    /** Converts a GUI pixel Y coordinate to the corresponding world block Z coordinate. */
    public int screenToBlockZ(double mouseY, int guiHeight) {
        double wz = this.centerZ + (mouseY - guiHeight * 0.5) * this.blocksPerPixel;
        return (int) Math.floor(clampWorld(wz));
    }

    public double centerX() {
        return this.centerX;
    }

    public double centerZ() {
        return this.centerZ;
    }

    public double blocksPerPixel() {
        return this.blocksPerPixel;
    }

    private static double clampWorld(double v) {
        return Math.max(-WORLD_LIMIT, Math.min(WORLD_LIMIT, v));
    }

    private static double clampScale(double v) {
        return Math.max(MIN_BLOCKS_PER_PIXEL, Math.min(MAX_BLOCKS_PER_PIXEL, v));
    }
}
