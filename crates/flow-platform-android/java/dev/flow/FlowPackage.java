package dev.flow;

/**
 * A verified signed package ({@link FlowTrust#openPackage}), ready to run
 * with {@link FlowView#runPackage}. Call {@link #close} if it will not run.
 */
public final class FlowPackage implements AutoCloseable {
    /** Why a package was refused (signature, certificate, revocation, rollback, ...). */
    public static final class RefusedException extends Exception {
        RefusedException(String message) {
            super(message);
        }
    }

    private long handle;
    /** The app's id. */
    public final String appId;
    /** The app's name. */
    public final String appName;
    /** The app's version string. */
    public final String version;
    /** The app's build number. */
    public final long build;
    /** SHA-256 of the whole package (hex): its identity for revocation. */
    public final String sha256;
    /** The id of the release key that signed it. */
    public final String signerKeyId;
    /** The lowest runtime that runs it. */
    public final String minRuntime;
    /** When it was signed (Unix seconds). */
    public final long signedAt;
    /** Whether its bytecode is compiled for this runtime and is what runs. */
    public final boolean hasCompatibleBytecode;

    FlowPackage(long handle, String[] info) {
        this.handle = handle;
        this.appId = info[0];
        this.appName = info[1];
        this.version = info[2];
        this.build = Long.parseLong(info[3]);
        this.sha256 = info[4];
        this.signerKeyId = info[5];
        this.minRuntime = info[6];
        this.signedAt = Long.parseLong(info[7]);
        this.hasCompatibleBytecode = "1".equals(info[8]);
    }

    synchronized long take() {
        if (handle == 0) throw new IllegalStateException("the package already ran or was closed");
        long h = handle;
        handle = 0;
        return h;
    }

    /** The live handle, for {@link FlowTrust#acceptPackage}; the package is not consumed. */
    synchronized long rawHandle() {
        if (handle == 0) throw new IllegalStateException("the package already ran or was closed");
        return handle;
    }

    @Override
    public synchronized void close() {
        if (handle != 0) {
            Native.packageFree(handle);
            handle = 0;
        }
    }
}
