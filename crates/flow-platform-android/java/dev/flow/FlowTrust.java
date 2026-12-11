package dev.flow;

import java.io.File;

/**
 * The keys, revocations and accepted builds that signed packages
 * ({@link #openPackage}) are verified against. Usable from any thread. The newest revocation
 * list and the highest build accepted per app persist in its state
 * directory, and packages' assets are extracted under it. Trusts no key
 * until {@link #addRoot}. Call {@link #close} when done.
 */
public final class FlowTrust implements AutoCloseable {
    private long handle;

    /**
     * Opens (or creates) the store in {@code stateDir}.
     *
     * @param stateDir where its state persists, e.g. under {@code getFilesDir()}
     * @throws IllegalStateException if the state cannot be read
     */
    public FlowTrust(File stateDir) {
        handle = Native.trustCreate(stateDir.getAbsolutePath());
        if (handle == 0) throw new IllegalStateException("cannot open the trust store in " + stateDir);
    }

    /**
     * Trusts a root public key (base64, as `flow keygen` writes it in a
     * {@code .pub} file): packages whose release key it certified load.
     *
     * @param publicKey the key
     * @return false for an invalid key
     */
    public boolean addRoot(String publicKey) {
        return Native.trustAddRoot(handle(), publicKey.trim());
    }

    /**
     * Applies a revocation list (the JSON `flow revoke` writes) signed by a
     * trusted root and newer than the one the store has.
     *
     * @param json the list
     * @return false if it is invalid, untrusted or not newer
     */
    public boolean updateRevocations(String json) {
        return Native.trustUpdateRevocations(handle(), json);
    }

    /**
     * Verifies the signed package {@code file} (`.fpkg`, written by `flow
     * publish`): its release key must be certified by a trusted root for the
     * app's id, not revoked, and its build not older than one accepted
     * before. Extracts its assets and accepts it (older builds of the app are
     * refused from now on). Slow for large packages: call it off the UI
     * thread, then {@link FlowView#runPackage} on it.
     *
     * @param file the package
     * @return the verified package
     * @throws FlowPackage.RefusedException with the reason
     */
    public FlowPackage openPackage(File file) throws FlowPackage.RefusedException {
        String[] info = new String[INFO_FIELDS];
        long pkg = Native.trustOpenPackage(handle(), file.getAbsolutePath(), info);
        if (pkg == 0) throw new FlowPackage.RefusedException(info[0] != null ? info[0] : "refused package");
        return new FlowPackage(pkg, info);
    }

    /**
     * {@link #openPackage} without accepting: the builds accepted before keep
     * verifying, so the app runs the package and calls {@link #acceptPackage}
     * once it proved healthy; if it fails before, the app can go back to the
     * package it ran before, which still verifies. Slow for large packages:
     * call it off the UI thread.
     *
     * @param file the package
     * @return the verified package
     * @throws FlowPackage.RefusedException with the reason
     */
    public FlowPackage verifyPackage(File file) throws FlowPackage.RefusedException {
        String[] info = new String[INFO_FIELDS];
        long pkg = Native.trustVerifyPackage(handle(), file.getAbsolutePath(), info);
        if (pkg == 0) throw new FlowPackage.RefusedException(info[0] != null ? info[0] : "refused package");
        return new FlowPackage(pkg, info);
    }

    /**
     * Accepts a verified package: older builds of its app are refused from
     * now on. The package still runs (accepting does not consume it).
     *
     * @param pkg a package from {@link #openPackage} or {@link #verifyPackage} that did not run yet
     * @throws FlowPackage.RefusedException if the package or its release key was revoked since it was verified
     */
    public void acceptPackage(FlowPackage pkg) throws FlowPackage.RefusedException {
        String[] error = new String[1];
        if (!Native.trustAcceptPackage(handle(), pkg.rawHandle(), error)) {
            throw new FlowPackage.RefusedException(error[0] != null ? error[0] : "cannot accept the package");
        }
    }

    /**
     * The highest build of {@code appId} accepted so far (older ones are
     * refused), or -1 when none was.
     */
    public long acceptedBuild(String appId) {
        return Native.trustAcceptedBuild(handle(), appId);
    }

    /** id, name, version, build, sha256, signer key id, min runtime, signed-at, bytecode match. */
    private static final int INFO_FIELDS = 9;

    long handle() {
        if (handle == 0) throw new IllegalStateException("FlowTrust is closed");
        return handle;
    }

    @Override
    public synchronized void close() {
        if (handle != 0) {
            Native.trustDestroy(handle);
            handle = 0;
        }
    }
}
