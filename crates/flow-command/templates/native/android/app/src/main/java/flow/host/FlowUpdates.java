package flow.host;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import dev.flow.FlowHostReply;
import dev.flow.FlowPackage;
import dev.flow.FlowTrust;
import dev.flow.FlowView;

/**
 * Over-the-air updates of the app's code: signed packages ({@code flow publish}, {@code .fpkg}) verified against
 * the roots the app ships with ({@code assets/flow-roots.txt}, from flow.json {@code updater.packages.roots}).
 *
 * <p>Files, in {@code <files>/flow-host/updates/}:
 *
 * <ul>
 *   <li>{@code next.fpkg}: downloaded and verified, runs at the next launch;
 *   <li>{@code trying.fpkg}: {@code next} once a launch runs it, until it proves healthy ({@link #HEALTHY_AFTER_MS}
 *       without a fatal error). It is then accepted (older builds are refused from then on) and becomes
 *       {@code current}. Still there at a launch, the last run crashed: it is deleted and the app goes back;
 *   <li>{@code current.fpkg}: the package that last proved healthy.
 * </ul>
 *
 * Every package is verified again at every launch: signature, certificate chain to a shipped root, revocations,
 * file hashes and the rollback floor. Anything refused falls back to the shipped bundle. The trust store's state is
 * in {@code <files>/flow-host/trust/}.
 *
 * <p>The app drives it with {@code host.call} ({@code import { host } from "@intacht/flow"}):
 *
 * <ul>
 *   <li>{@code await host.call("flow.updates.download", { url })}: downloads (HTTPS), verifies and stages a package
 *       for the next launch; answers {@code { version, build }};
 *   <li>{@code await host.call("flow.updates.status")}: {@code { running, version, build, pending, enabled }};
 *   <li>{@code await host.call("flow.updates.revocations", { json })}: applies a revocation list ({@code flow
 *       revoke}).
 * </ul>
 */
final class FlowUpdates {
    private static final String TAG = "flow";
    static final String NEXT = "next.fpkg";
    static final String TRYING = "trying.fpkg";
    static final String CURRENT = "current.fpkg";
    /** How long a package on trial runs without a fatal error before it is accepted. */
    static final long HEALTHY_AFTER_MS = 10_000;

    private final Context context;
    private final File dir;
    /** Null when the app ships no roots: no package ever runs. */
    private final FlowTrust trust;
    private final boolean debuggable;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService io = Executors.newSingleThreadExecutor();

    /** Main thread only. */
    private boolean onTrial;
    private boolean healthyOrFailed;
    private volatile String runningVersion;
    private volatile long runningBuild = -1;

    FlowUpdates(Context context) {
        this.context = context.getApplicationContext();
        File root = new File(context.getFilesDir(), "flow-host");
        dir = new File(root, "updates");
        dir.mkdirs();
        debuggable = (context.getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0;
        List<String> roots = readRoots();
        FlowTrust opened = null;
        if (!roots.isEmpty()) {
            try {
                opened = new FlowTrust(new File(root, "trust"));
                for (String key : roots) {
                    if (!opened.addRoot(key)) Log.e(TAG, "flow-roots.txt: invalid root key, ignored");
                }
            } catch (IllegalStateException e) {
                Log.e(TAG, "updates are off: " + e.getMessage());
                opened = null;
            }
        }
        trust = opened;
    }

    /** The roots in {@code assets/flow-roots.txt}: one base64 key a line. */
    private List<String> readRoots() {
        List<String> roots = new ArrayList<>();
        try (InputStream in = context.getAssets().open("flow-roots.txt");
             BufferedReader reader = new BufferedReader(new InputStreamReader(in, StandardCharsets.UTF_8))) {
            for (String line; (line = reader.readLine()) != null; ) {
                line = line.trim();
                if (!line.isEmpty() && !line.startsWith("#")) roots.add(line);
            }
        } catch (IOException e) {
            // No roots: the app runs only what it ships with.
        }
        return roots;
    }

    private File file(String name) {
        return new File(dir, name);
    }

    /** Picks what runs, off the main thread, and calls {@code then} on the main thread. */
    void launch(MainActivity.Launch then) {
        if (trust == null) {
            then.run(null);
            return;
        }
        io.execute(() -> {
            FlowPackage pkg = pick();
            main.post(() -> then.run(pkg));
        });
    }

    /** IO thread. */
    private FlowPackage pick() {
        File trying = file(TRYING);
        if (trying.exists()) {
            Log.w(TAG, "the last update crashed before it proved healthy: going back");
            trying.delete();
        }
        File next = file(NEXT);
        if (next.exists() && next.renameTo(trying)) {
            FlowPackage pkg = verify(trying);
            if (pkg != null) {
                main.post(() -> onTrial = true);
                Log.i(TAG, "trying update " + pkg.version + " (build " + pkg.build + ")");
                return running(pkg);
            }
            trying.delete();
        }
        File current = file(CURRENT);
        if (current.exists()) {
            FlowPackage pkg = verify(current);
            if (pkg != null) return running(pkg);
            current.delete();
        }
        return null;
    }

    private FlowPackage running(FlowPackage pkg) {
        runningVersion = pkg.version;
        runningBuild = pkg.build;
        return pkg;
    }

    /** Verifies without accepting; null (logged) when refused. */
    private FlowPackage verify(File file) {
        try {
            FlowPackage pkg = trust.verifyPackage(file);
            if (!context.getPackageName().equals(pkg.appId)) {
                pkg.close();
                Log.e(TAG, file.getName() + " is for " + pkg.appId + ", not this app: refused");
                return null;
            }
            return pkg;
        } catch (FlowPackage.RefusedException e) {
            Log.e(TAG, file.getName() + " refused: " + e.getMessage());
            return null;
        }
    }

    /** The package {@link #launch} picked started. Main thread. */
    void started() {
        if (onTrial) main.postDelayed(this::healthy, HEALTHY_AFTER_MS);
    }

    /** A fatal error. True when a package on trial failed and the shipped bundle should run now. Main thread. */
    boolean failed() {
        if (!onTrial || healthyOrFailed) return false;
        healthyOrFailed = true;
        Log.e(TAG, "the update failed on trial: going back to the shipped app");
        runningVersion = null;
        runningBuild = -1;
        io.execute(() -> file(TRYING).delete());
        return true;
    }

    private void healthy() {
        if (healthyOrFailed) return;
        healthyOrFailed = true;
        io.execute(() -> {
            File trying = file(TRYING);
            // Verified again and accepted under the store's lock, so a revocation since launch still wins.
            try (FlowPackage pkg = trust.verifyPackage(trying)) {
                trust.acceptPackage(pkg);
                File current = file(CURRENT);
                current.delete();
                if (!trying.renameTo(current)) throw new IOException("cannot move " + trying + " to " + current);
                Log.i(TAG, "update " + pkg.version + " (build " + pkg.build + ") proved healthy");
            } catch (Exception e) {
                Log.e(TAG, "cannot accept the update: " + e.getMessage());
                trying.delete();
            }
        });
    }

    /** The app's {@code flow.updates.*} calls. */
    void register(FlowView view) {
        view.handle("flow.updates.status", (data, reply) -> {
            Map<String, Object> status = new HashMap<>();
            status.put("enabled", trust != null);
            status.put("running", runningVersion != null ? "package" : "bundle");
            status.put("version", runningVersion);
            status.put("build", runningBuild >= 0 ? runningBuild : null);
            status.put("pending", file(NEXT).exists());
            reply.resolve(status);
        });
        view.handle("flow.updates.download", (data, reply) -> {
            String url = string(data, "url");
            if (trust == null) {
                reply.reject("ERR_FLOW_UPDATES_OFF: the app ships no roots (flow.json updater.packages.roots)");
            } else if (url == null || !(url.startsWith("https://") || (debuggable && url.startsWith("http://")))) {
                reply.reject("ERR_FLOW_UPDATE_URL: an https:// url is needed");
            } else {
                io.execute(() -> download(url, reply));
            }
        });
        view.handle("flow.updates.revocations", (data, reply) -> {
            String json = string(data, "json");
            if (trust == null) {
                reply.reject("ERR_FLOW_UPDATES_OFF: the app ships no roots");
            } else if (json == null || !trust.updateRevocations(json)) {
                reply.reject("ERR_FLOW_REVOCATIONS_REFUSED: invalid, untrusted or not newer");
            } else {
                reply.resolve(null);
            }
        });
    }

    /** IO thread: downloads to a temporary file, verifies it and makes it {@code next.fpkg}. */
    private void download(String url, FlowHostReply reply) {
        File part = file("download.part");
        try {
            HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
            connection.setConnectTimeout(15_000);
            connection.setReadTimeout(30_000);
            try {
                int code = connection.getResponseCode();
                if (code != 200) throw new IOException("HTTP " + code);
                try (InputStream in = connection.getInputStream(); OutputStream out = new FileOutputStream(part)) {
                    byte[] buffer = new byte[64 * 1024];
                    for (int n; (n = in.read(buffer)) > 0; ) out.write(buffer, 0, n);
                }
            } finally {
                connection.disconnect();
            }
            FlowPackage pkg = verify(part);
            if (pkg == null) throw new IOException("ERR_FLOW_PACKAGE_REFUSED: the package does not verify (see the log)");
            Map<String, Object> info = new HashMap<>();
            info.put("version", pkg.version);
            info.put("build", pkg.build);
            pkg.close();
            File next = file(NEXT);
            next.delete();
            if (!part.renameTo(next)) throw new IOException("cannot stage the package");
            reply.resolve(info);
        } catch (Exception e) {
            part.delete();
            reply.reject(e.getMessage() != null ? e.getMessage() : e.toString());
        }
    }

    private static String string(Object data, String key) {
        if (!(data instanceof Map)) return null;
        Object value = ((Map<?, ?>) data).get(key);
        return value instanceof String ? (String) value : null;
    }

    void close() {
        io.shutdown();
        if (trust != null) trust.close();
    }
}
