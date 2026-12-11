import UIKit

/// The app's window. Links that open the app (flow.json "schemes", Universal
/// Links) go to the FLOW app, at launch and while it runs.
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let controller = FlowViewController()

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        for context in connectionOptions.urlContexts {
            controller.open(context.url)
        }
        for activity in connectionOptions.userActivities {
            if let url = activity.webpageURL { controller.open(url) }
        }
    }

    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        for context in URLContexts {
            controller.open(context.url)
        }
    }

    func scene(_ scene: UIScene, continue userActivity: NSUserActivity) {
        if let url = userActivity.webpageURL { controller.open(url) }
    }
}
