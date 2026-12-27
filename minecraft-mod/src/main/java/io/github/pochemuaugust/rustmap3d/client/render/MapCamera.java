package io.github.pochemuaugust.rustmap3d.client.render;

import org.joml.Matrix3f;
import org.joml.Matrix4f;
import org.joml.Vector3f;

/**
 * Interactive 3D orbit, pan and zoom camera for the fullscreen world map.
 *
 * <p>World-space target coordinates are stored in {@code double} precision and all rendering
 * matrices are built in <b>camera-relative space</b> (eye at {@code (0, 0, 0)}) so {@code float}
 * GPU uniforms and chunk-local vertices stay jitter-free across the entire {@code ±30,000,000}
 * Minecraft coordinate range.
 */
public final class MapCamera {
    public static final float MIN_PITCH_DEG = 15.0f;
    public static final float MAX_PITCH_DEG = 89.0f;
    public static final float MIN_DISTANCE = 16.0f;
    public static final float MAX_DISTANCE = 4096.0f;
    public static final float DEFAULT_PITCH_DEG = 55.0f;
    public static final float DEFAULT_YAW_DEG = 180.0f; // North-up (-Z at top of screen)
    public static final float DEFAULT_DISTANCE = 160.0f;
    public static final float DEFAULT_FOV_DEG = 50.0f;

    private double targetX;
    private double targetY = 64.0;
    private double targetZ;
    private float yawDeg = DEFAULT_YAW_DEG;
    private float pitchDeg = DEFAULT_PITCH_DEG;
    private float distance = DEFAULT_DISTANCE;

    /** Centers the camera pivot on {@code (worldX, worldY, worldZ)}. */
    public void centerOn(double worldX, double worldY, double worldZ) {
        if (!Double.isFinite(worldX) || !Double.isFinite(worldY) || !Double.isFinite(worldZ)) {
            return;
        }
        this.targetX = clampCoord(worldX);
        this.targetY = Math.max(-128.0, Math.min(512.0, worldY));
        this.targetZ = clampCoord(worldZ);
    }

    /** Resets orbit angles and zoom distance to the default North-up isometric overview. */
    public void resetOrientation() {
        this.yawDeg = DEFAULT_YAW_DEG;
        this.pitchDeg = DEFAULT_PITCH_DEG;
        this.distance = DEFAULT_DISTANCE;
    }

    /** Rotates the camera around the target pivot (in degrees). */
    public void orbit(double deltaYawDeg, double deltaPitchDeg) {
        if (!Double.isFinite(deltaYawDeg) || !Double.isFinite(deltaPitchDeg)) {
            return;
        }
        float rawYaw = (float) ((this.yawDeg + deltaYawDeg) % 360.0);
        this.yawDeg = rawYaw < 0.0f ? rawYaw + 360.0f : rawYaw;
        this.pitchDeg = clamp((float) (this.pitchDeg + deltaPitchDeg), MIN_PITCH_DEG, MAX_PITCH_DEG);
    }

    /**
     * Pans the target horizontally in response to a screen-space mouse drag, scaled proportionally
     * to zoom {@link #distance()} and aligned with {@link #yawDeg()}.
     */
    public void panScreenDrag(double dragPixelsX, double dragPixelsY, int guiHeight) {
        if (!Double.isFinite(dragPixelsX) || !Double.isFinite(dragPixelsY)) {
            return;
        }
        int safeH = Math.max(1, guiHeight);
        double worldPerPixel = (2.0 * this.distance * Math.tan(Math.toRadians(DEFAULT_FOV_DEG * 0.5))) / safeH;
        // Dragging mouse right/down moves the map under the cursor -> camera target shifts left/up.
        double rightMove = -dragPixelsX * worldPerPixel;
        double forwardMove = dragPixelsY * worldPerPixel / Math.max(0.35, Math.sin(Math.toRadians(this.pitchDeg)));
        panHorizontal(forwardMove, rightMove);
    }

    /**
     * Pans the target horizontally along the camera's forward and right ground-plane vectors
     * (used for {@code WASD} / arrow keys).
     */
    public void panHorizontal(double forwardBlocks, double rightBlocks) {
        if (!Double.isFinite(forwardBlocks) || !Double.isFinite(rightBlocks)) {
            return;
        }
        double yawRad = Math.toRadians(this.yawDeg);
        // At yaw = 180 (looking North, -Z): sin=0, cos=-1 -> forward=(0, -1), right=(+1, 0).
        double fwdX = -Math.sin(yawRad);
        double fwdZ = Math.cos(yawRad);
        double rightX = -fwdZ;
        double rightZ = fwdX;

        this.targetX = clampCoord(this.targetX + fwdX * forwardBlocks + rightX * rightBlocks);
        this.targetZ = clampCoord(this.targetZ + fwdZ * forwardBlocks + rightZ * rightBlocks);
    }

    /** Exponentially zooms in ({@code scrollDelta > 0}) or out ({@code scrollDelta < 0}). */
    public void zoom(double scrollDelta) {
        if (!Double.isFinite(scrollDelta) || scrollDelta == 0.0) {
            return;
        }
        double factor = Math.pow(0.86, scrollDelta);
        this.distance = clamp((float) (this.distance * factor), MIN_DISTANCE, MAX_DISTANCE);
    }

    public double targetX() {
        return this.targetX;
    }

    public double targetY() {
        return this.targetY;
    }

    public double targetZ() {
        return this.targetZ;
    }

    public float yawDeg() {
        return this.yawDeg;
    }

    public float pitchDeg() {
        return this.pitchDeg;
    }

    public float distance() {
        return this.distance;
    }

    /** Camera eye offset from {@code target} along X. */
    public double eyeOffsetX() {
        double pitchRad = Math.toRadians(this.pitchDeg);
        double yawRad = Math.toRadians(this.yawDeg);
        return Math.sin(yawRad) * Math.cos(pitchRad) * this.distance;
    }

    /** Camera eye offset from {@code target} along Y. */
    public double eyeOffsetY() {
        return Math.sin(Math.toRadians(this.pitchDeg)) * this.distance;
    }

    /** Camera eye offset from {@code target} along Z. */
    public double eyeOffsetZ() {
        double pitchRad = Math.toRadians(this.pitchDeg);
        double yawRad = Math.toRadians(this.yawDeg);
        return -Math.cos(yawRad) * Math.cos(pitchRad) * this.distance;
    }

    public double eyeWorldX() {
        return this.targetX + eyeOffsetX();
    }

    public double eyeWorldY() {
        return this.targetY + eyeOffsetY();
    }

    public double eyeWorldZ() {
        return this.targetZ + eyeOffsetZ();
    }

    /**
     * Computes blocks-per-pixel scale for 2D top-down mode matching the current zoom distance.
     */
    public float blocksPerPixel2d(int textureHeight) {
        int safeH = Math.max(1, textureHeight);
        double worldHeight = 2.0 * this.distance * Math.tan(Math.toRadians(DEFAULT_FOV_DEG * 0.5));
        return (float) Math.max(0.25, Math.min(32.0, worldHeight / safeH));
    }

    /** Pans the target in North-up 2D top-down mode by screen-pixel drag deltas. */
    public void pan2dScreenDrag(double dragPixelsX, double dragPixelsY, double guiBlocksPerPixel) {
        if (!Double.isFinite(dragPixelsX) || !Double.isFinite(dragPixelsY)) {
            return;
        }
        this.targetX = clampCoord(this.targetX - dragPixelsX * guiBlocksPerPixel);
        this.targetZ = clampCoord(this.targetZ - dragPixelsY * guiBlocksPerPixel);
    }

    /**
     * Writes the combined perspective-projection &times; camera-centered-view matrix into
     * {@code dest} assuming OpenGL {@code [-1, 1]} depth clip space.
     */
    public Matrix4f buildViewProjectionMatrix(int framebufferWidth, int framebufferHeight, Matrix4f dest) {
        return buildViewProjectionMatrix(framebufferWidth, framebufferHeight, false, dest);
    }

    /**
     * Writes the combined perspective-projection &times; camera-centered-view matrix into
     * {@code dest} for either Vulkan ({@code zZeroToOne = true}) or OpenGL ({@code false}).
     */
    public Matrix4f buildViewProjectionMatrix(
            int framebufferWidth,
            int framebufferHeight,
            boolean zZeroToOne,
            Matrix4f dest
    ) {
        float aspect = (float) Math.max(1, framebufferWidth) / (float) Math.max(1, framebufferHeight);
        float near = Math.max(1.5f, this.distance * 0.02f);
        float far = Math.max(1024.0f, this.distance * 8.0f + 768.0f);

        float offX = (float) eyeOffsetX();
        float offY = (float) eyeOffsetY();
        float offZ = (float) eyeOffsetZ();

        return dest.setPerspective((float) Math.toRadians(DEFAULT_FOV_DEG), aspect, near, far, zZeroToOne)
                .lookAt(0.0f, 0.0f, 0.0f, -offX, -offY, -offZ, 0.0f, 1.0f, 0.0f);
    }

    /**
     * Computes the camera-relative translation of chunk {@code (chunkX, chunkZ)} in {@code double}
     * precision before converting to {@code float}.
     */
    public Vector3f chunkRelativeOffset(int chunkX, int chunkZ, Vector3f dest) {
        double worldMinX = (double) chunkX * 16.0;
        double worldMinZ = (double) chunkZ * 16.0;
        return dest.set(
                (float) (worldMinX - eyeWorldX()),
                (float) (-eyeWorldY()),
                (float) (worldMinZ - eyeWorldZ())
        );
    }

    /** Computes the camera-relative offset of an arbitrary world-space point. */
    public Vector3f worldRelativeOffset(double worldX, double worldY, double worldZ, Vector3f dest) {
        return dest.set(
                (float) (worldX - eyeWorldX()),
                (float) (worldY - eyeWorldY()),
                (float) (worldZ - eyeWorldZ())
        );
    }

    /**
     * Builds the 3&times;3 orientation + zoom-adaptive scale matrix for the 3D player marker
     * (whose model-space nose points toward {@code +Z}, i.e. Minecraft {@code yaw = 0} South).
     */
    public Matrix3f playerMarkerTransform(float playerYawDeg, Matrix3f dest) {
        float scale = clamp(this.distance * 0.028f, 1.0f, 14.0f);
        return dest.identity()
                .rotateY((float) -Math.toRadians(playerYawDeg))
                .scale(scale);
    }

    /**
     * Selects the appropriate chunk LOD ({@code 0..4}) from horizontal distance to the camera
     * focus and current zoom {@link #distance()}.
     */
    public int selectLod(int chunkX, int chunkZ) {
        double centerX = chunkX * 16.0 + 8.0;
        double centerZ = chunkZ * 16.0 + 8.0;
        double dx = centerX - this.targetX;
        double dz = centerZ - this.targetZ;
        double horizBlocks = Math.hypot(dx, dz);
        // Blend horizontal distance with zoom altitude so zooming way out coarsens nearby chunks too.
        double effectiveBlocks = horizBlocks + Math.max(0.0, this.distance - 140.0) * 0.55;

        if (effectiveBlocks <= 112.0) {
            return 0;
        }
        if (effectiveBlocks <= 240.0) {
            return 1;
        }
        if (effectiveBlocks <= 448.0) {
            return 2;
        }
        if (effectiveBlocks <= 832.0) {
            return 3;
        }
        return 4;
    }

    private static double clampCoord(double v) {
        return Math.max(-30_000_000.0, Math.min(30_000_000.0, v));
    }

    private static float clamp(float v, float min, float max) {
        return Math.max(min, Math.min(max, v));
    }
}
