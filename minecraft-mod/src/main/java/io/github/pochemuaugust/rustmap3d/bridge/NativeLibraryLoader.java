package io.github.pochemuaugust.rustmap3d.bridge;

import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.InvocationTargetException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Locale;
import java.util.Objects;

/**
 * Locates or extracts the bundled {@code rustmap3d_native} shared library and instantiates the
 * Java 22+ FFM bridge reflectively so the main mod classes remain valid Java 21 bytecode.
 */
public final class NativeLibraryLoader {
    /** Minimum Java feature release providing the finalized FFM API (JEP 454). */
    public static final int MIN_FFM_JAVA_FEATURE = 22;

    /** Optional JVM property overriding the path to the native shared library. */
    public static final String OVERRIDE_PATH_PROPERTY = "rustmap3d.native.path";

    private static final String FFM_BRIDGE_CLASS =
            "io.github.pochemuaugust.rustmap3d.ffm.FfmNativeBridge";

    private NativeLibraryLoader() {
    }

    /** Whether the current JVM supports the finalized Java 22+ FFM API. */
    public static boolean isFfmRuntimeSupported() {
        return Runtime.version().feature() >= MIN_FFM_JAVA_FEATURE;
    }

    /**
     * Loads the native library from {@code -Drustmap3d.native.path} if set, otherwise extracts
     * the platform binary bundled under {@code /natives/<os>-<arch>/} inside the mod JAR.
     */
    public static NativeBridge loadBundled() {
        ensureJava22();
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

    /**
     * Loads the native library from an explicit filesystem path.
     */
    public static NativeBridge loadFromPath(Path libraryPath) {
        Objects.requireNonNull(libraryPath, "libraryPath");
        ensureJava22();
        if (!Files.isRegularFile(libraryPath)) {
            throw new NativeBridgeException("Native library file does not exist: " + libraryPath);
        }
        try {
            Class<?> implClass = Class.forName(
                    FFM_BRIDGE_CLASS, true, NativeLibraryLoader.class.getClassLoader());
            Constructor<?> ctor = implClass.getConstructor(Path.class);
            return (NativeBridge) ctor.newInstance(libraryPath.toAbsolutePath());
        } catch (InvocationTargetException e) {
            Throwable cause = e.getCause() != null ? e.getCause() : e;
            if (cause instanceof NativeBridgeException nbe) {
                throw nbe;
            }
            throw new NativeBridgeException("Failed to initialize FFM native bridge", cause);
        } catch (ReflectiveOperationException | UnsupportedClassVersionError e) {
            throw new NativeBridgeException("Failed to load Java 22+ FFM bridge class", e);
        }
    }

    private static void ensureJava22() {
        int current = Runtime.version().feature();
        if (current < MIN_FFM_JAVA_FEATURE) {
            throw new NativeBridgeException(
                    "Java 22+ is required for the FFM native bridge, but running on Java " + current);
        }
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
