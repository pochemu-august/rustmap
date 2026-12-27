package io.github.pochemuaugust.rustmap3d.bridge;

import io.github.pochemuaugust.rustmap3d.ffm.FfmNativeBridge;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Locale;
import java.util.Objects;

/**
 * Locates or extracts the bundled {@code rustmap3d_native} shared library and constructs
 * {@link FfmNativeBridge} directly using the finalized Java 25+ Foreign Function &amp; Memory API.
 */
public final class NativeLibraryLoader {
    /** Optional JVM property overriding the path to the native shared library. */
    public static final String OVERRIDE_PATH_PROPERTY = "rustmap3d.native.path";

    private NativeLibraryLoader() {
    }

    /**
     * Loads the native library from {@code -Drustmap3d.native.path} if set, otherwise extracts
     * the platform binary bundled under {@code /natives/<os>-<arch>/} inside the mod JAR.
     */
    public static NativeBridge loadBundled() {
        String override = System.getProperty(OVERRIDE_PATH_PROPERTY);
        if (override != null && !override.isBlank()) {
            return loadFromPath(Path.of(override));
        }
        String resourcePath = bundledResourcePath();
        try (InputStream in = NativeLibraryLoader.class.getResourceAsStream(resourcePath)) {
            if (in == null) {
                throw new NativeBridgeException(
                        "Bundled native library not found on classpath: " + resourcePath);
            }
            Path tempDir = Files.createTempDirectory("rustmap3d-native-");
            tempDir.toFile().deleteOnExit();
            Path extracted = tempDir.resolve(libraryFileName());
            Files.copy(in, extracted, StandardCopyOption.REPLACE_EXISTING);
            extracted.toFile().deleteOnExit();
            return loadFromPath(extracted);
        } catch (IOException e) {
            throw new NativeBridgeException("Failed to extract bundled native library", e);
        }
    }

    /** Loads the native library from an explicit filesystem path. */
    public static NativeBridge loadFromPath(Path libraryPath) {
        Objects.requireNonNull(libraryPath, "libraryPath");
        if (!Files.isRegularFile(libraryPath)) {
            throw new NativeBridgeException("Native library file does not exist: " + libraryPath);
        }
        return new FfmNativeBridge(libraryPath.toAbsolutePath());
    }

    static String bundledResourcePath() {
        return "/natives/" + platformClassifier() + "/" + libraryFileName();
    }

    static String platformClassifier() {
        String os = System.getProperty("os.name", "").toLowerCase(Locale.ROOT);
        String arch = System.getProperty("os.arch", "").toLowerCase(Locale.ROOT);
        String normOs;
        if (os.contains("win")) {
            normOs = "windows";
        } else if (os.contains("mac") || os.contains("darwin")) {
            normOs = "macos";
        } else if (os.contains("nux") || os.contains("nix")) {
            normOs = "linux";
        } else {
            throw new NativeBridgeException("Unsupported operating system: " + os);
        }
        String normArch = switch (arch) {
            case "amd64", "x86_64" -> "x86_64";
            case "aarch64", "arm64" -> "aarch64";
            default -> throw new NativeBridgeException("Unsupported CPU architecture: " + arch);
        };
        return normOs + "-" + normArch;
    }

    static String libraryFileName() {
        String os = System.getProperty("os.name", "").toLowerCase(Locale.ROOT);
        if (os.contains("win")) {
            return "rustmap3d_native.dll";
        }
        if (os.contains("mac") || os.contains("darwin")) {
            return "librustmap3d_native.dylib";
        }
        return "librustmap3d_native.so";
    }
}
