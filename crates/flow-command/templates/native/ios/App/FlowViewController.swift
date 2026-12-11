import UIKit
import FlowEngine

/// The FLOW app, full screen. What runs, in this order:
///
/// 1. a Debug build with a dev server (`flow native build ios --dev`):
///    `flow dev`, with hot reload;
/// 2. a newer signed package of the app's code it downloaded
///    (`FlowUpdates`), verified against the roots it ships with;
/// 3. the bundle it ships with (`flow/bundle.flowc`).
///
/// Register your native components and host handlers in `viewDidLoad`,
/// before the app loads.
final class FlowViewController: UIViewController {
    private let app = FlowAppView()
    private let updates = FlowUpdates()

    override func loadView() {
        view = app
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        // An app on its own, not a module inside another app: room to grow.
        app.limits = FlowLimits(memoryMB: 1024, loadBudget: 30, callBudget: 10, maxNodes: 1_000_000)
        updates.register(app)
        app.onError = { [weak self] message in
            NSLog("flow: %@", message)
            // A package on trial that fails goes back to the shipped bundle at once.
            if let self, self.updates.failed() { self.loadBundle() }
        }

        // Your native components and handlers go here, e.g.
        // app.register(component: "pay.button") { context in PayButton(context) }
        // app.handle("analytics.track") { data in ...; return nil }

        load()
    }

    /// Hands a link the app was opened with to the FLOW app (it waits for the app to load).
    func open(_ url: URL) {
        app.openURL(url)
    }

    private func load() {
        #if DEBUG
        if let server = Bundle.main.object(forInfoDictionaryKey: "FlowDevServer") as? String,
           !server.isEmpty, let url = URL(string: server)
        {
            do {
                try app.connectDevServer(url)
                return
            } catch {
                NSLog("flow: cannot connect to %@ (%@), running the bundled app", server, "\(error)")
            }
        }
        #endif
        Task { @MainActor in
            if let package = await updates.launch() {
                app.run(package)
                updates.started()
            } else {
                loadBundle()
            }
        }
    }

    private func loadBundle() {
        guard let url = Bundle.main.url(forResource: "bundle", withExtension: "flowc", subdirectory: "flow") else {
            NSLog("flow: flow/bundle.flowc is missing: build with `flow native build ios`")
            return
        }
        do {
            try app.loadBundle(at: url)
        } catch {
            NSLog("flow: %@", "\(error)")
        }
    }

    override var preferredStatusBarStyle: UIStatusBarStyle { FlowAppView.preferredStatusBarStyle }
    override var prefersStatusBarHidden: Bool { FlowAppView.prefersStatusBarHidden }
    override var preferredStatusBarUpdateAnimation: UIStatusBarAnimation {
        FlowAppView.preferredStatusBarUpdateAnimation
    }
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        FlowAppView.supportedInterfaceOrientations ?? .all
    }
}
