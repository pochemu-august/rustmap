package io.github.pochemuaugust.rustmap.client.render;

/**
 * Pure 2D top-down camera for the infinite seed-map atlas across {@code ±30,000,000} blocks.
 *
 * <p>Supports both deterministic instant operations (used by unit tests and direct drags) and
 * smooth cursor-anchored exponential zoom &amp; animated fly-to transitions for an immersive,
 * web-grade navigation feel.
 */
public final class Map2dCamera {
    public static final double WORLD_LIMIT = 30_000_000.0;
    public static final double MIN_BLOCKS_PER_PIXEL = 0.25;
    public static final double MAX_BLOCKS_PER_PIXEL = 96.0;
    public static final double DEFAULT_BLOCKS_PER_PIXEL = 4.0;

    private double centerX;
    private double centerZ;
    private double blocksPerPixel = DEFAULT_BLOCKS_PER_PIXEL;

    // Smooth animation targets & cursor-zoom anchor state
    private double targetCenterX;
    private double targetCenterZ;
    private double targetBpp = DEFAULT_BLOCKS_PER_PIXEL;
    private boolean animatingPan;
    private boolean animatingZoom;
    private double zoomAnchorWorldX;
    private double zoomAnchorWorldZ;
    private double zoomAnchorOffsetX;
    private double zoomAnchorOffsetZ;
    private boolean hasZoomAnchor;

    /** Centers the 2D atlas immediately on world coordinates {@code (worldX, worldZ)}. */
    public void centerOn(double worldX, double worldZ) {
        if (!Double.isFinite(worldX) || !Double.isFinite(worldZ)) {
            return;
        }
        this.centerX = clampWorld(worldX);
        this.centerZ = clampWorld(worldZ);
        this.targetCenterX = this.centerX;
        this.targetCenterZ = this.centerZ;
        this.animatingPan = false;
        this.hasZoomAnchor = false;
    }

    /** Smoothly glides the camera to {@code (worldX, worldZ)} and clamps zoom to {@code maxBpp}. */
    public void flyTo(double worldX, double worldZ, double maxBpp) {
        if (!Double.isFinite(worldX) || !Double.isFinite(worldZ)) {
            return;
        }
        double tx = clampWorld(worldX);
        double tz = clampWorld(worldZ);
        double dist = Math.hypot(tx - this.centerX, tz - this.centerZ);
        // For huge cross-world jumps (> 12k blocks), snap close first so we don't sweep empty tiles.
        if (dist > 12_000.0) {
            this.centerX = tx;
            this.centerZ = tz;
            this.targetCenterX = tx;
            this.targetCenterZ = tz;
            this.animatingPan = false;
        } else {
            this.targetCenterX = tx;
            this.targetCenterZ = tz;
            this.animatingPan = dist > 0.5;
        }
        this.hasZoomAnchor = false;
        if (Double.isFinite(maxBpp) && this.targetBpp > maxBpp) {
            this.targetBpp = clampScale(maxBpp);
            this.animatingZoom = true;
        }
    }

    /** Resets zoom scale immediately to the default regional overview ({@code 4.0} blocks/pixel). */
    public void resetZoom() {
        this.blocksPerPixel = DEFAULT_BLOCKS_PER_PIXEL;
        this.targetBpp = DEFAULT_BLOCKS_PER_PIXEL;
        this.animatingZoom = false;
        this.hasZoomAnchor = false;
    }

    /** Pans the map center by screen-pixel drag deltas. */
    public void panScreenDrag(double dragPixelsX, double dragPixelsY) {
        if (!Double.isFinite(dragPixelsX) || !Double.isFinite(dragPixelsY)) {
            return;
        }
        this.centerX = clampWorld(this.centerX - dragPixelsX * this.blocksPerPixel);
        this.centerZ = clampWorld(this.centerZ - dragPixelsY * this.blocksPerPixel);
        this.targetCenterX = this.centerX;
        this.targetCenterZ = this.centerZ;
        this.animatingPan = false;
        this.hasZoomAnchor = false;
    }

    /** Pans the map center directly in world blocks (North = {@code -Z}, East = {@code +X}). */
    public void panBlocks(double deltaX, double deltaZ) {
        if (!Double.isFinite(deltaX) || !Double.isFinite(deltaZ)) {
            return;
        }
        this.centerX = clampWorld(this.centerX + deltaX);
        this.centerZ = clampWorld(this.centerZ + deltaZ);
        this.targetCenterX = this.centerX;
        this.targetCenterZ = this.centerZ;
        this.animatingPan = false;
        this.hasZoomAnchor = false;
    }

    /** Immediate exponential zoom around the screen center. */
    public void zoom(double scrollDelta) {
        if (!Double.isFinite(scrollDelta) || scrollDelta == 0.0) {
            return;
        }
        double factor = Math.pow(0.84, scrollDelta);
        this.blocksPerPixel = clampScale(this.blocksPerPixel * factor);
        this.targetBpp = this.blocksPerPixel;
        this.animatingZoom = false;
        this.hasZoomAnchor = false;
    }

    /** Smoothly zooms around a specific GUI screen point {@code (mouseX, mouseY)}. */
    public void zoomSmoothAt(
            double scrollDelta,
            double mouseX,
            double mouseY,
            int guiWidth,
            int guiHeight
    ) {
        if (!Double.isFinite(scrollDelta) || scrollDelta == 0.0) {
            return;
        }
        double offX = mouseX - guiWidth * 0.5;
        double offZ = mouseY - guiHeight * 0.5;
        this.zoomAnchorWorldX = clampWorld(this.centerX + offX * this.blocksPerPixel);
        this.zoomAnchorWorldZ = clampWorld(this.centerZ + offZ * this.blocksPerPixel);
        this.zoomAnchorOffsetX = offX;
        this.zoomAnchorOffsetZ = offZ;
        this.hasZoomAnchor = !this.animatingPan;

        double factor = Math.pow(0.82, scrollDelta);
        this.targetBpp = clampScale(this.targetBpp * factor);
        this.animatingZoom = true;
    }

    /** Advances smooth pan &amp; zoom interpolation for frame delta {@code dtSeconds}. */
    public void tickSmooth(double dtSeconds) {
        if (dtSeconds <= 0.0 || (!this.animatingPan && !this.animatingZoom)) {
            return;
        }
        double alpha = 1.0 - Math.exp(-20.0 * Math.min(0.1, dtSeconds));

        if (this.animatingZoom) {
            double diff = this.targetBpp - this.blocksPerPixel;
            if (Math.abs(diff) <= this.targetBpp * 0.002) {
                this.blocksPerPixel = this.targetBpp;
                this.animatingZoom = false;
            } else {
                this.blocksPerPixel = clampScale(this.blocksPerPixel + diff * alpha);
            }
            if (this.hasZoomAnchor && !this.animatingPan) {
                this.centerX = clampWorld(this.zoomAnchorWorldX - this.zoomAnchorOffsetX * this.blocksPerPixel);
                this.centerZ = clampWorld(this.zoomAnchorWorldZ - this.zoomAnchorOffsetZ * this.blocksPerPixel);
                this.targetCenterX = this.centerX;
                this.targetCenterZ = this.centerZ;
            }
            if (!this.animatingZoom) {
                this.hasZoomAnchor = false;
            }
        }

        if (this.animatingPan) {
            double dx = this.targetCenterX - this.centerX;
            double dz = this.targetCenterZ - this.centerZ;
            if (Math.hypot(dx, dz) <= Math.max(0.25, this.blocksPerPixel * 0.35)) {
                this.centerX = this.targetCenterX;
                this.centerZ = this.targetCenterZ;
                this.animatingPan = false;
            } else {
                this.centerX = clampWorld(this.centerX + dx * alpha);
                this.centerZ = clampWorld(this.centerZ + dz * alpha);
            }
        }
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
