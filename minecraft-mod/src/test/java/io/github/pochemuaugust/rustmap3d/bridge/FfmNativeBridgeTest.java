package io.github.pochemuaugust.rustmap3d.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.file.Path;
import java.util.Optional;
import org.junit.jupiter.api.Test;

class FfmNativeBridgeTest {

    private static Path nativeLibPath() {
        String prop = System.getProperty("rustmap3d.test.nativeLib");
        if (prop == null || prop.isBlank()) {
            throw new IllegalStateException("System property rustmap3d.test.nativeLib is not set");
        }
        return Path.of(prop);
    }

    @Test
    void abiVersionAndZeroLeakLifecycle() {
        try (NativeBridge probe = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(NativeBridge.EXPECTED_ABI_VERSION, probe.abiVersion());
            // The open probe holds exactly one native Rm3dContext.
            assertEquals(1L, probe.liveObjects());

            try (NativeBridge second = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
                assertEquals(2L, probe.liveObjects());
                second.updatePlayer(12.5, 64.0, -33.2, 180.0f, 0.0f, 0);
                Optional<String> desc = second.describeContext();
                assertTrue(desc.isPresent());
                // Rm3dBytes buffer from describeContext() must already be freed.
                assertEquals(2L, probe.liveObjects());
            }

            // Closing `second` must immediately release its Rm3dContext.
            assertEquals(1L, probe.liveObjects());
        }
    }

    @Test
    void dimensionKeyResolutionMatchesRustCore() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(0, bridge.dimensionFromKey("minecraft:overworld"));
            assertEquals(1, bridge.dimensionFromKey("minecraft:the_nether"));
            assertEquals(2, bridge.dimensionFromKey("minecraft:the_end"));
            assertEquals(2, bridge.dimensionFromKey("the_end"));
            assertEquals(NativeBridge.DIMENSION_UNKNOWN, bridge.dimensionFromKey("custom:void"));
            assertEquals(NativeBridge.DIMENSION_UNKNOWN, bridge.dimensionFromKey(""));
        }
    }

    @Test
    void playerUpdateRoundTripAndDescription() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertEquals(Optional.empty(), bridge.describeContext());

            PlayerInfo info = bridge.updatePlayer(-17.5, 70.2, 520.0, -450.0f, 120.0f, 0);
            assertEquals(-18, info.blockX());
            assertEquals(70, info.blockY());
            assertEquals(520, info.blockZ());
            assertEquals(-2, info.chunkX());
            assertEquals(32, info.chunkZ());
            assertEquals(-1, info.regionX());
            assertEquals(1, info.regionZ());
            assertEquals(4, info.sectionY());
            assertEquals(3, info.facingId());
            assertEquals("east", info.facingName());
            assertEquals(0, info.dimensionId());
            assertTrue(info.inBuildRange());
            assertEquals(1L, info.updateCount());
            assertEquals(270.0f, info.yaw(), 1.0e-4f);
            assertEquals(90.0f, info.pitch(), 1.0e-4f);

            String summary = bridge.describeContext().orElseThrow();
            assertEquals(
                    "[minecraft:overworld] block (-18, 70, 520) chunk (-2, 32) region (-1, 1) "
                            + "section 4 facing east yaw 270.0 pitch 90.0 updates 1",
                    summary
            );

            // Nether above build height clears FLAG_IN_BUILD_RANGE.
            PlayerInfo netherHigh = bridge.updatePlayer(0.0, 260.0, 0.0, 0.0f, 0.0f, 1);
            assertFalse(netherHigh.inBuildRange());
            assertEquals(2L, netherHigh.updateCount());
            assertEquals("south", netherHigh.facingName());
        }
    }

    @Test
    void invalidInputsThrowWithoutCorruptingContext() {
        try (NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath())) {
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(Double.NaN, 64.0, 0.0, 0.0f, 0.0f, 0)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(50_000_000.0, 64.0, 0.0, 0.0f, 0.0f, 0)
            );
            assertThrows(
                    NativeBridgeException.class,
                    () -> bridge.updatePlayer(0.0, 64.0, 0.0, 0.0f, 0.0f, 99)
            );

            // Failed calls must not increment updateCount or populate describeContext.
            assertEquals(Optional.empty(), bridge.describeContext());
            PlayerInfo ok = bridge.updatePlayer(1.0, 64.0, 1.0, 0.0f, 0.0f, 0);
            assertEquals(1L, ok.updateCount());
        }
    }

    @Test
    void useAfterCloseThrowsIllegalState() {
        NativeBridge bridge = NativeLibraryLoader.loadFromPath(nativeLibPath());
        bridge.close();
        // Idempotent close:
        bridge.close();
        assertThrows(IllegalStateException.class, bridge::abiVersion);
    }

    @Test
    void bundledClasspathExtractionLoadsAndClosesCleanly() {
        try (NativeBridge bridge = NativeLibraryLoader.loadBundled()) {
            assertEquals(NativeBridge.EXPECTED_ABI_VERSION, bridge.abiVersion());
            PlayerInfo info = bridge.updatePlayer(0.0, 64.0, 0.0, 0.0f, 0.0f, 0);
            assertEquals(0, info.chunkX());
            assertEquals(0, info.chunkZ());
        }
    }
}
