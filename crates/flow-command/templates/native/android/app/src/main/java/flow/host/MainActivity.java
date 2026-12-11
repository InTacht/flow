package flow.host;

import android.app.Activity;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.View;

import dev.flow.FlowPackage;
import dev.flow.FlowView;

/**
 * The FLOW app, full screen. What runs, in this order:
 *
 * <ol>
 *   <li>a debug build with a dev server ({@code flow native build android --dev}): {@code flow dev}, with hot reload;
 *   <li>a newer signed package of the app's code it downloaded ({@link FlowUpdates}), verified against the roots it
 *       ships with;
 *   <li>the bundle it ships with ({@code assets/flow}).
 * </ol>
 *
 * Register your native components and host handlers in {@link #onCreate}, before the app loads.
 */
public class MainActivity extends Activity {
    private static final String TAG = "flow";

    private FlowView view;
    private FlowUpdates updates;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        edgeToEdge();
        view = new FlowView(this);
        // An app on its own, not a module inside another app: room to grow.
        view.setLimits(1024, 0, 30_000, 10_000, 1_000_000);
        setContentView(view);

        updates = new FlowUpdates(this);
        updates.register(view);
        view.setErrorListener(message -> {
            Log.e(TAG, message);
            // A package on trial that fails goes back to the shipped bundle at once.
            if (updates.failed()) view.loadAssetBundle("flow");
        });

        // Your native components and handlers go here, e.g.
        // view.registerComponent("pay.button", PayButton::new);
        // view.handle("analytics.track", (data, reply) -> { ...; reply.resolve(null); });

        handleIntent(getIntent());
        load();
    }

    private void load() {
        String devServer = devServer();
        if (devServer != null) {
            if (view.connectDevServer(devServer)) return;
            Log.w(TAG, "cannot connect to " + devServer + ", running the bundled app");
        }
        updates.launch(pkg -> {
            if (pkg == null) {
                view.loadAssetBundle("flow");
            } else {
                view.runPackage(pkg);
                updates.started();
            }
        });
    }

    /** The dev server of a debuggable build, or null. */
    private String devServer() {
        if ((getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) == 0) return null;
        try {
            ApplicationInfo info = getPackageManager().getApplicationInfo(getPackageName(), PackageManager.GET_META_DATA);
            String url = info.metaData != null ? info.metaData.getString("flow.devServer") : null;
            return url == null || url.isEmpty() ? null : url;
        } catch (PackageManager.NameNotFoundException e) {
            return null;
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIntent(intent);
    }

    /** Links (flow.json "schemes") and notification taps go to the app. */
    private void handleIntent(Intent intent) {
        if (intent == null) return;
        view.handleNotificationIntent(intent);
        view.handleUrlSchemeIntent(intent);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (!view.handleBack()) super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        view.destroy();
        updates.close();
        super.onDestroy();
    }

    /** The app draws under the system bars; the view gives it their insets as the safe area. */
    @SuppressWarnings("deprecation")
    private void edgeToEdge() {
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        getWindow().setStatusBarColor(0);
        getWindow().setNavigationBarColor(0);
    }

    /** What {@link FlowUpdates#launch} found to run: a verified package, or null for the bundle. */
    interface Launch {
        void run(FlowPackage pkg);
    }
}
