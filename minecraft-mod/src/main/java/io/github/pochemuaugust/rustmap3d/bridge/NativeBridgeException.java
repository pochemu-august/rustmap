package io.github.pochemuaugust.rustmap3d.bridge;

/**
 * Thrown when loading or calling the native Rust core fails.
 */
public final class NativeBridgeException extends RuntimeException {
    public NativeBridgeException(String message) {
        super(message);
    }

    public NativeBridgeException(String message, Throwable cause) {
        super(message, cause);
    }
}
