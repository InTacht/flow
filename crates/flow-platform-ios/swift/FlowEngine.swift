// FlowEngine: embedding flow apps in iOS apps.
//
//     let app = FlowAppView(frame: container.bounds)
//     container.addSubview(app)
//     app.onError = { message in print(message) }
//     try app.loadBundle(at: Bundle.main.url(forResource: "bundle", withExtension: "qbc", subdirectory: "flow")!)
//
// Signed packages (`flow publish`), e.g. downloaded updates:
//
//     let trust = try FlowTrust(stateDirectory: applicationSupport.appendingPathComponent("flow"))
//     try trust.addRoot("<root.pub>")
//     try await app.loadPackage(at: downloaded, trust: trust)
//
// Built over the C ABI of `src/embed.rs` (`include/flow.h`), imported
// privately: apps only see this module.

import UIKit
internal import FlowEngineC

/// Why flow refused something: an invalid bundle, grant, key or revocation
/// list, a refused package, a missing development build.
public struct FlowError: Error, LocalizedError, CustomStringConvertible, Sendable {
    /// What went wrong.
    public let message: String

    /// The message.
    public var description: String { message }
    /// The message.
    public var errorDescription: String? { message }
}

/// Throws the error string `error` returned, if any (freeing it).
private func check(_ error: UnsafeMutablePointer<CChar>?) throws {
    guard let error else { return }
    let message = String(cString: error)
    flow_string_free(error)
    throw FlowError(message: message)
}

/// Where the apps an `FlowAppView` loads keep their caches, and how much each
/// keeps: today the images they download, kept as the server sent them so
/// they show again without a download (and offline).
public struct FlowCacheOptions: Equatable, Sendable {
    /// The root of the apps' caches: each app's in `<root>/<app id>`.
    public enum Location: Equatable, Sendable {
        /// `flow` in the app's Caches (the system may clear it for space).
        case system
        /// A directory of the app's choosing.
        case directory(URL)
        /// Nothing on disk.
        case off
    }

    /// How much one cache keeps.
    public enum Policy: Equatable, Sendable {
        /// Its default size (images: 256 MB).
        case `default`
        /// At most this many megabytes (MiB); the least recently used go first.
        case maxSize(megabytes: Int)
        /// Not kept on disk.
        case off
    }

    /// Where: `.system` by default.
    public var location: Location
    /// The images the apps download: `.default` by default.
    public var images: Policy

    public init(location: Location = .system, images: Policy = .default) {
        self.location = location
        self.images = images
    }
}

/// The VM limits of an app (`nil`: the default).
public struct FlowLimits: Sendable, Equatable {
    /// JS heap in MB (default 256, for an app embedded in another). Running out stops the app.
    public var memoryMB: UInt32?
    /// Interpreter stack in KB (default 4096, also the maximum).
    public var stackKB: UInt32?
    /// Time to evaluate the bundle, in seconds (default 10).
    public var loadBudget: TimeInterval?
    /// Time of any other call into JS (one event, timer or frame), in
    /// seconds (default 2). An overrun call is cut off.
    public var callBudget: TimeInterval?
    /// Nodes the app may keep (default 200 000).
    public var maxNodes: UInt32?

    /// Limits; `nil` keeps a default.
    public init(
        memoryMB: UInt32? = nil,
        stackKB: UInt32? = nil,
        loadBudget: TimeInterval? = nil,
        callBudget: TimeInterval? = nil,
        maxNodes: UInt32? = nil
    ) {
        self.memoryMB = memoryMB
        self.stackKB = stackKB
        self.loadBudget = loadBudget
        self.callBudget = callBudget
        self.maxNodes = maxNodes
    }
}

/// Holds an error handler for the C callback.
private final class ErrorHandlerBox {
    let handler: (String) -> Void
    init(_ handler: @escaping (String) -> Void) { self.handler = handler }
}

/// A view running a flow app. Add it to any hierarchy, then load a bundle,
/// a signed package or (with `FlowEngineDev.xcframework`) a dev server.
/// Loading again replaces the running app; the app stops when the view is
/// deallocated.
@MainActor
public final class FlowAppView: UIView {
    private let app: OpaquePointer
    /// What ``onOpenURL`` holds.
    private var openURLHandler: (@MainActor (URL) -> Bool)?

    /// Creates the view. `trace` logs per-commit timings.
    public init(frame: CGRect = .zero, trace: Bool = false) {
        app = flow_app_create(frame, trace)
        super.init(frame: frame)
        attach()
    }

    /// Creates the view from a storyboard or nib.
    public required init?(coder: NSCoder) {
        app = flow_app_create(.zero, false)
        super.init(coder: coder)
        attach()
    }

    private func attach() {
        let content = flow_app_view(app)
        content.frame = bounds
        content.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(content)
    }

    deinit {
        // UIKit releases views on the main thread.
        flow_app_destroy(app)
    }

    /// Receives fatal app errors (load failures, uncaught JS exceptions) on
    /// the main thread. They are always logged; development builds also
    /// show them over the app.
    public var onError: ((String) -> Void)? {
        didSet {
            guard let onError else {
                flow_app_set_error_handler(app, nil, nil, nil)
                return
            }
            let box = Unmanaged.passRetained(ErrorHandlerBox(onError)).toOpaque()
            flow_app_set_error_handler(
                app,
                { context, message in
                    let box = Unmanaged<ErrorHandlerBox>.fromOpaque(context!).takeUnretainedValue()
                    box.handler(String(cString: message))
                },
                box,
                { context in Unmanaged<ErrorHandlerBox>.fromOpaque(context!).release() }
            )
        }
    }

    /// The VM limits of the apps loaded from now on.
    public var limits = FlowLimits() {
        didSet {
            let ms = { (seconds: TimeInterval?) -> UInt32 in
                seconds.map { UInt32(clamping: Int(($0 * 1000).rounded())) } ?? 0
            }
            flow_app_set_limits(
                app, limits.memoryMB ?? 0, limits.stackKB ?? 0, ms(limits.loadBudget),
                ms(limits.callBudget), limits.maxNodes ?? 0)
        }
    }

    /// Whether scroll views make the views of their content only near their
    /// viewport (`true`, the default), or all of it (`false`). Turned off,
    /// what is not made yet is made in the next frames, e.g. to draw a whole
    /// scroll view into an image (a long screenshot); turned on again, what
    /// is far away is given up. Applies to the running app and the apps
    /// loaded from now on.
    public var contentCulling = true {
        didSet { flow_app_set_content_culling(app, contentCulling) }
    }

    /// Gives the address of the apps loaded from now on (`UrlScheme.setUrl`)
    /// to the system as the current `NSUserActivity`, so Handoff continues it
    /// on the user's other devices. An `http(s)` address is a web page, which
    /// the other device opens in its browser; any other needs `<bundle id>.url`
    /// in the app's Info.plist `NSUserActivityTypes`, and comes back to the
    /// other device's app (`scene(_:continue:)`, or
    /// `application(_:continue:restorationHandler:)` without scenes) with the
    /// URL in its `userInfo["url"]`: pass it to ``openURL(_:)``. Applies from
    /// the next load: a change removes the running app, as ``limits`` does.
    /// Off by default.
    public var handoff = false {
        didSet { flow_app_set_handoff(app, handoff) }
    }

    /// The directory the storage (`flow/storage`) of the apps loaded from now
    /// on is kept in. `nil`: each app's own, `flow/<app id>` in the app's
    /// Application Support (the id of `flow.json`, `flow/default` without
    /// one).
    public var storageDirectory: URL? {
        didSet {
            // A file path is always UTF-8, so this cannot fail.
            try? check(flow_app_set_storage_directory(app, storageDirectory?.path))
        }
    }

    /// Where the apps this view loads keep their caches (the images they
    /// downloaded, so they show again without a download and offline) and
    /// how much each keeps. Applies from the next load.
    public var cacheOptions = FlowCacheOptions() {
        didSet { applyCacheOptions() }
    }

    private func applyCacheOptions() {
        var c = FlowEngineC.FlowCacheOptions()
        c.size = UInt32(MemoryLayout<FlowEngineC.FlowCacheOptions>.size)
        var directory: String?
        switch cacheOptions.location {
        case .system: c.location = UInt32(FLOW_CACHE_LOCATION_SYSTEM)
        case .directory(let url):
            c.location = UInt32(FLOW_CACHE_LOCATION_DIRECTORY)
            directory = url.path
        case .off: c.location = UInt32(FLOW_CACHE_LOCATION_OFF)
        }
        switch cacheOptions.images {
        case .default: c.images = UInt32(FLOW_CACHE_POLICY_DEFAULT)
        case .maxSize(let megabytes):
            c.images = UInt32(FLOW_CACHE_POLICY_MAX_SIZE)
            c.images_max_mb = UInt32(clamping: megabytes)
        case .off: c.images = UInt32(FLOW_CACHE_POLICY_OFF)
        }
        // Valid by construction (a file path is UTF-8), so this cannot fail.
        guard let directory else {
            try? check(flow_app_set_cache(app, &c))
            return
        }
        directory.withCString { path in
            c.directory = path
            try? check(flow_app_set_cache(app, &c))
        }
    }

    /// The host app's language, standing in for the user's: what `Intl`
    /// formats for by default and what `locale()` (`flow/device`) reads, at
    /// once and for every app loaded later. `nil` follows the system's.
    public var locale: Locale? {
        didSet {
            // Every `Locale` identifier (`zh_Hans_CN`) is one flow reads.
            try? check(flow_app_set_locale(app, locale?.identifier))
        }
    }

    /// The host app's text size relative to the default (1), standing in for
    /// Dynamic Type's: texts and inputs are laid out again at it and
    /// `fontScale()` reads it, at once and for every app loaded later; lengths
    /// stay as they are. `nil` follows the system's.
    public var fontScale: CGFloat? {
        didSet {
            flow_app_set_font_scale(app, Float(fontScale ?? 0))
        }
    }

    /// The launch parameters of the apps loaded from now on: what the app
    /// reads synchronously at start as `host.params` (`flow/host`), such as the
    /// conversation a notification opens. Values are JSON objects (`String`,
    /// `NSNumber`, `Bool`, `[Any]`, `[String: Any]`, `NSNull`). A running app
    /// keeps the parameters it started with; later requests are events
    /// (``send(_:_:)``).
    public var params: [String: Any] = [:] {
        didSet {
            guard let json = jsonText(params) else {
                return print("[flow] the parameters are not JSON")
            }
            try? check(json.withCString { flow_app_set_host_params(app, $0) })
        }
    }

    /// Overrides the app's theme with the host's: a theme file of shadcn/ui's
    /// (`{ "cssVars": { "theme": { … }, "light": { … }, "dark": { … } } }`,
    /// values as CSS writes them, the format of `flow.json`'s `"theme"`). Its
    /// tokens win over the app's of the same names, in light and dark mode;
    /// the app's others stay, so a branded host sets only what its brand
    /// changes (`primary`, `radius`, ...). Call it before or after loading:
    /// it applies at once (classes such as `bg-primary` are resolved again)
    /// and to every app loaded later, from its first frame. `nil` gives the
    /// app its own theme back. Throws why the file does not parse; the
    /// overrides then stay as they were.
    public func setThemeOverrides(_ json: String?) throws {
        try check(flow_app_set_theme_overrides(app, json))
    }

    /// Registers a font file (TrueType, OpenType, WOFF or WOFF2) the host
    /// ships, so every app this view loads can name its family in
    /// `fontFamily` without bundling the file. Call it before or after
    /// loading: a font registered before a load is in that app's first
    /// frame, and one registered while an app runs is used from the next
    /// layout. Throws when `data` is not a font.
    public func registerFont(_ data: Data) throws {
        try data.withUnsafeBytes { raw in
            try check(flow_app_register_font(
                app,
                raw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                data.count
            ))
        }
    }

    /// Grants the apps loaded from now on at most these capabilities: JSON in
    /// the form of `flow.json`'s `capabilities` (`nil`: what each app
    /// declares). A request must be allowed by both.
    public func grantCapabilities(_ json: String?) throws {
        try check(flow_app_set_granted_capabilities(app, json))
    }

    /// Runs a bundle written by `flow build`; assets come from `assets` next
    /// to it. Bytecode (`bundle.flowc`) loads only from inside the app bundle;
    /// elsewhere load `bundle.js`, or use signed packages.
    public func loadBundle(at url: URL) throws {
        try check(flow_app_load_bundle(app, url.path))
    }

    /// Runs a verified package (``FlowTrust/openPackage(at:)``).
    public func run(_ package: FlowPackage) {
        guard let handle = package.take() else {
            onError?("the package already ran")
            return
        }
        flow_app_run_package(app, handle)
    }

    /// Verifies the signed package at `url` with `trust` (off the main
    /// thread) and runs it. Throws why it was refused; the running app stays.
    @discardableResult
    public func loadPackage(at url: URL, trust: FlowTrust) async throws -> FlowPackage.Info {
        let package = try await trust.openPackage(at: url)
        run(package)
        return package.info
    }

    /// Development: loads from a `flow dev` server (`ws://host:port/ws`) and
    /// reloads on every change. Throws without development support
    /// (`FlowEngine.xcframework` rather than `FlowEngineDev`).
    public func connectDevServer(_ url: URL) throws {
        try check(flow_app_connect_dev_server(app, url.absoluteString))
    }

    /// The status bar style the running apps asked for: return it from the
    /// host view controller's `preferredStatusBarStyle`.
    public static var preferredStatusBarStyle: UIStatusBarStyle { flow_status_bar_style() }

    /// Whether the running apps hid the status bar (`prefersStatusBarHidden`).
    public static var prefersStatusBarHidden: Bool { flow_status_bar_hidden() }

    /// How status bar changes animate (`preferredStatusBarUpdateAnimation`).
    public static var preferredStatusBarUpdateAnimation: UIStatusBarAnimation {
        flow_status_bar_animation()
    }

    /// The orientations the page shown asked for, `nil` for the controller's own.
    public static var supportedInterfaceOrientations: UIInterfaceOrientationMask? {
        let mask = flow_supported_orientations()
        return mask.isEmpty ? nil : mask
    }
}

/// The root keys, revocations and accepted builds that signed packages are
/// verified against. The newest revocation list and the highest build
/// accepted per app persist in its state directory, and packages' assets are
/// extracted under it. Thread-safe.
public final class FlowTrust: @unchecked Sendable {
    private let handle: OpaquePointer

    /// Opens (or creates) the store in `stateDirectory`, e.g. under
    /// Application Support. It trusts no key until `addRoot`.
    public init(stateDirectory: URL) throws {
        var error: UnsafeMutablePointer<CChar>?
        guard let handle = flow_trust_create(stateDirectory.path, &error) else {
            try check(error)
            throw FlowError(message: "cannot open the trust store")
        }
        self.handle = handle
    }

    deinit {
        flow_trust_destroy(handle)
    }

    /// Trusts a root public key (base64, `<name>.pub` from `flow keygen`):
    /// packages whose release key it certified load.
    public func addRoot(_ publicKey: String) throws {
        try check(flow_trust_add_root(handle, publicKey.trimmingCharacters(in: .whitespacesAndNewlines)))
    }

    /// Applies a revocation list (the JSON `flow revoke` writes) signed by a
    /// trusted root; it must be newer than the one the store has.
    public func updateRevocations(_ json: String) throws {
        try check(flow_trust_update_revocations(handle, json))
    }

    /// Verifies the signed package at `url` (`.fpkg`, from `flow publish`)
    /// off the calling thread: its release key must be certified by a trusted
    /// root for its app id, not revoked, and its build not older than one
    /// accepted before. Extracts its assets and accepts it (older builds of
    /// the app are refused from now on). Run it with `FlowAppView.run`.
    public func openPackage(at url: URL) async throws -> FlowPackage {
        try await open(url, accept: true)
    }

    /// `openPackage(at:)` without accepting: the builds accepted before keep
    /// verifying, so the app can run the package and call
    /// `acceptPackage(_:)` once it proved healthy; if it fails before, the
    /// app can go back to the package it ran before, which still verifies.
    public func verifyPackage(at url: URL) async throws -> FlowPackage {
        try await open(url, accept: false)
    }

    private func open(_ url: URL, accept: Bool) async throws -> FlowPackage {
        let path = url.path
        return try await Task.detached(priority: .userInitiated) {
            var error: UnsafeMutablePointer<CChar>?
            let package = accept
                ? flow_trust_open_package(self.handle, path, &error)
                : flow_trust_verify_package(self.handle, path, &error)
            guard let package else {
                try check(error)
                throw FlowError(message: "refused package")
            }
            return FlowPackage(package)
        }.value
    }

    /// Accepts a verified package: older builds of its app are refused from
    /// now on. The package still runs (accepting does not consume it).
    /// Throws when the package or its release key was revoked since it was
    /// verified, or the package already ran.
    public func acceptPackage(_ package: FlowPackage) throws {
        guard let raw = package.rawHandle else {
            throw FlowError(message: "the package already ran")
        }
        try check(flow_trust_accept_package(handle, raw))
    }

    /// The highest build of `appId` accepted so far (older ones are
    /// refused), or nil when none was.
    public func acceptedBuild(forApp appId: String) -> UInt64? {
        let build = flow_trust_accepted_build(handle, appId)
        return build >= 0 ? UInt64(build) : nil
    }
}

/// A verified signed package, ready to run once (`FlowAppView.run`).
public final class FlowPackage: @unchecked Sendable {
    /// The app a package holds.
    public struct Info: Sendable, Equatable {
        /// Its id (`com.example.app`).
        public let id: String
        /// Its display name.
        public let name: String
        /// Its version string.
        public let version: String
        /// Its build number.
        public let build: UInt64
        /// SHA-256 of the whole package (hex): its identity for revocation.
        public let sha256: String
        /// The id of the release key that signed it.
        public let signerKeyId: String
        /// The lowest runtime that runs it.
        public let minRuntime: String
        /// When it was signed (Unix seconds).
        public let signedAt: UInt64
        /// Whether its bytecode is compiled for this runtime and is what
        /// runs (a package signed for another bytecode version runs from
        /// its source instead).
        public let hasCompatibleBytecode: Bool
    }

    /// The app it holds.
    public let info: Info
    private var handle: OpaquePointer?
    private let lock = NSLock()

    fileprivate init(_ handle: OpaquePointer) {
        self.handle = handle
        info = Info(
            id: String(cString: flow_package_app_id(handle)),
            name: String(cString: flow_package_app_name(handle)),
            version: String(cString: flow_package_app_version(handle)),
            build: flow_package_app_build(handle),
            sha256: String(cString: flow_package_sha256(handle)),
            signerKeyId: String(cString: flow_package_key_id(handle)),
            minRuntime: String(cString: flow_package_min_runtime(handle)),
            signedAt: flow_package_signed_at(handle),
            hasCompatibleBytecode: flow_package_has_bytecode(handle))
    }

    /// The live handle, or nil once the package ran or was freed.
    fileprivate var rawHandle: OpaquePointer? {
        lock.lock()
        defer { lock.unlock() }
        return handle
    }

    fileprivate func take() -> OpaquePointer? {
        lock.lock()
        defer { lock.unlock() }
        let taken = handle
        handle = nil
        return taken
    }

    deinit {
        flow_package_free(handle)
    }
}

/// A native component the app registers for `nativeComponent(name, ...)` in
/// JS (`flow/native`): a map, a player, any view of the app's own.
@MainActor
public protocol FlowComponent: AnyObject {
    /// Its view; it fills the box flow lays out (decoration, frame and
    /// touches are the box's).
    var view: UIView { get }
    /// Prop `name` changed (`nil`: removed). Values are JSON objects
    /// (`String`, `NSNumber`, `[Any]`, `[String: Any]`, `NSNull`); every prop
    /// the app set comes right after the component is made.
    func setProp(_ name: String, _ value: Any?)
    /// JS called `ref.command(name, args)`.
    func command(_ name: String, _ args: Any?)
    /// Prop `name`, bound to an animated value, moved to `value` (on the
    /// frames it changes, without JS).
    func setAnimatedNumber(_ name: String, _ value: Double)
    /// Prop `name`, bound to an animated color, moved to `argb`
    /// (0xAARRGGBB).
    func setAnimatedColor(_ name: String, _ argb: UInt32)
}

extension FlowComponent {
    /// Ignores commands.
    public func command(_ name: String, _ args: Any?) {}
    /// `setProp` with the number, an `NSNumber` as JSON props have.
    public func setAnimatedNumber(_ name: String, _ value: Double) { setProp(name, NSNumber(value: value)) }
    /// `setProp` with the color (0xAARRGGBB), an `NSNumber`.
    public func setAnimatedColor(_ name: String, _ argb: UInt32) { setProp(name, NSNumber(value: argb)) }
}

/// What a component tells its app: its events and its own size.
/// Thread-safe.
public final class FlowComponentContext: @unchecked Sendable {
    private let handle: OpaquePointer

    fileprivate init(_ handle: OpaquePointer) {
        self.handle = handle
    }

    deinit {
        flow_component_context_free(handle)
    }

    /// Emits `event` with `data` (anything `JSONSerialization` takes): the JS
    /// handler `on<Event>` gets it.
    public func emit(_ event: String, _ data: Any? = nil) {
        guard let data else { return flow_component_emit(handle, event, nil) }
        guard JSONSerialization.isValidJSONObject([data]),
            let json = try? JSONSerialization.data(withJSONObject: data, options: .fragmentsAllowed)
        else {
            return print("[flow] event \(event) of a component: data is not JSON")
        }
        String(decoding: json, as: UTF8.self).withCString { flow_component_emit(handle, event, $0) }
    }

    /// The component's own size (points): used where its style leaves a
    /// dimension open (e.g. content-sized views).
    public func setSize(_ size: CGSize) {
        flow_component_set_size(handle, Double(size.width), Double(size.height))
    }
}

/// Holds a registration's factory for the C callbacks.
private final class ComponentFactoryBox {
    let make: @MainActor (FlowComponentContext) -> FlowComponent
    init(_ make: @escaping @MainActor (FlowComponentContext) -> FlowComponent) { self.make = make }
}

/// Holds a component for the C callbacks.
private final class ComponentBox {
    let component: FlowComponent
    init(_ component: FlowComponent) { self.component = component }
}

/// JSON from flow as Foundation objects.
private func jsonObject(_ json: UnsafePointer<CChar>?) -> Any? {
    guard let json else { return nil }
    let data = Data(bytes: json, count: strlen(json))
    return try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
}

/// Foundation objects as JSON text (`nil`: JSON `null`); `nil` when they are
/// not JSON.
private func jsonText(_ value: Any?) -> String? {
    guard let value, !(value is NSNull) else { return "null" }
    guard JSONSerialization.isValidJSONObject([value]),
        let json = try? JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed)
    else { return nil }
    return String(decoding: json, as: UTF8.self)
}

/// The answer to a call of the app (`host.call` in `flow/host`): give it once,
/// from any thread, with ``resolve(_:)`` or ``reject(_:)``. A reply released
/// unanswered fails the call. A post's reply (``isPost``) goes nowhere.
public final class FlowHostReply: @unchecked Sendable {
    private var call: OpaquePointer?
    private let lock = NSLock()

    /// Whether this answers a post (`host.post`), which expects none.
    public let isPost: Bool

    fileprivate init(_ call: OpaquePointer?) {
        self.call = call
        isPost = call == nil
    }

    private func take() -> OpaquePointer? {
        lock.lock()
        defer { lock.unlock() }
        let taken = call
        call = nil
        return taken
    }

    /// Answers with `value` (anything `JSONSerialization` takes; `nil` is
    /// `null`): the app's promise resolves with it.
    public func resolve(_ value: Any? = nil) {
        guard let call = take() else { return }
        guard let json = jsonText(value) else {
            return flow_host_call_reject(call, "the embedding app's answer is not JSON")
        }
        json.withCString { flow_host_call_resolve(call, $0) }
    }

    /// Fails the call: the app's promise rejects with an `Error` of `message`.
    public func reject(_ message: String) {
        guard let call = take() else { return }
        flow_host_call_reject(call, message)
    }

    deinit {
        flow_host_call_free(call)
    }
}

/// Holds a host handler for the C callback.
private final class HostHandlerBox {
    let handler: @MainActor (Any?, FlowHostReply) -> Void
    init(_ handler: @escaping @MainActor (Any?, FlowHostReply) -> Void) { self.handler = handler }
}

extension FlowAppView {
    /// Sends event `name` with `data` (anything `JSONSerialization` takes) to
    /// the running app: its `host.on(name, listener)` listeners get it
    /// (`flow/host`). An app that does not listen to `name` yet keeps the event
    /// until it does; while no app runs, it waits for the next one loaded. It
    /// never waits for the app.
    public func send(_ name: String, _ data: Any? = nil) {
        guard let json = jsonText(data) else {
            return print("[flow] event \(name): data is not JSON")
        }
        do {
            try check(json.withCString { flow_app_send_host_event(app, name, $0) })
        } catch {
            print("[flow] event \(name): \(error)")
        }
    }

    /// Hands `url`, one the embedding app was opened with (its scene's
    /// `openURLContexts`, or the `webpageURL` of a Universal Link that
    /// reaches `scene(_:continue:)`), to the running app: its
    /// `UrlScheme.on("open")` listeners get it (`flow`) when it is of a scheme
    /// or a web link the app claims. While no app runs, the next one loaded
    /// gets it.
    public func openURL(_ url: URL) {
        do {
            try check(url.absoluteString.withCString { flow_app_open_url(app, $0) })
        } catch {
            print("[flow] open URL \(url): \(error)")
        }
    }

    /// Handles the app's calls (`await host.call(name, data)`) and posts
    /// (`host.post(name, data)`) of `name` on the main thread, replacing the
    /// handler it had: `handler` gets the data (JSON as Foundation objects,
    /// `nil` for `null`) and the reply, which it gives once, now or later,
    /// from any thread. The app's calls of a name without a handler fail at
    /// once.
    public func handle(_ name: String, _ handler: @escaping @MainActor (_ data: Any?, _ reply: FlowHostReply) -> Void) {
        let box = Unmanaged.passRetained(HostHandlerBox(handler)).toOpaque()
        flow_app_set_host_handler(
            app, name,
            { context, json, call in
                let box = Unmanaged<HostHandlerBox>.fromOpaque(context!).takeUnretainedValue()
                let data = jsonObject(json).flatMap { $0 is NSNull ? nil : $0 }
                let reply = FlowHostReply(call)
                // flow calls it on the main thread.
                MainActor.assumeIsolated { box.handler(data, reply) }
            },
            box,
            { context in Unmanaged<HostHandlerBox>.fromOpaque(context!).release() }
        )
    }

    /// Handles the app's calls and posts of `name` with an async function: its
    /// result (anything `JSONSerialization` takes) answers the call, and an
    /// error it throws rejects it with the error's description.
    public func handle(_ name: String, _ handler: @escaping @MainActor (_ data: Any?) async throws -> Any?) {
        handle(name) { (data: Any?, reply: FlowHostReply) in
            Task { @MainActor in
                do {
                    reply.resolve(try await handler(data))
                } catch {
                    reply.reject(error.localizedDescription)
                }
            }
        }
    }

    /// Removes the handler of `name`: the app's calls of it fail at once from
    /// now on, its posts are dropped.
    public func removeHandler(_ name: String) {
        flow_app_set_host_handler(app, name, nil, nil, nil)
    }

    /// Takes the URLs the app opens (`openUrl` of `flow/device`, a
    /// `TextView`'s links when it opens them) before the system does, on the
    /// main thread: return `true` when the embedding app handled the URL (routed
    /// it through its own router; the app's `openUrl` resolves `{ opened: true }`), `false`
    /// for the system to open it (`UIApplication.open`). `nil` (the default):
    /// the system opens every URL. URLs reach it checked and granted (the
    /// app's `openUrl` capability).
    public var onOpenURL: (@MainActor (URL) -> Bool)? {
        get { openURLHandler }
        set {
            openURLHandler = newValue
            guard let newValue else {
                return flow_app_set_open_url_handler(app, nil, nil, nil)
            }
            let box = Unmanaged.passRetained(OpenURLHandlerBox(newValue)).toOpaque()
            flow_app_set_open_url_handler(
                app,
                { context, url in
                    let box = Unmanaged<OpenURLHandlerBox>.fromOpaque(context!).takeUnretainedValue()
                    guard let url = URL(string: String(cString: url)) else { return false }
                    // flow calls it on the main thread.
                    return MainActor.assumeIsolated { box.handler(url) }
                },
                box,
                { context in Unmanaged<OpenURLHandlerBox>.fromOpaque(context!).release() }
            )
        }
    }
}

/// Holds a URL handler for the C callback.
private final class OpenURLHandlerBox {
    let handler: @MainActor (URL) -> Bool
    init(_ handler: @escaping @MainActor (URL) -> Bool) { self.handler = handler }
}

extension FlowAppView {
    /// Registers native component `name` (`nativeComponent(name, ...)` in
    /// JS): `make` makes one for every element created from now on.
    public func register(component name: String, _ make: @escaping @MainActor (FlowComponentContext) -> FlowComponent) {
        let factory = Unmanaged.passRetained(ComponentFactoryBox(make)).toOpaque()
        var callbacks = FlowComponentCallbacks(
            create: { factory, context in
                let box = Unmanaged<ComponentFactoryBox>.fromOpaque(factory!).takeUnretainedValue()
                // flow calls it on the main thread.
                let component = MainActor.assumeIsolated { box.make(FlowComponentContext(context)) }
                return Unmanaged.passRetained(ComponentBox(component)).toOpaque()
            },
            view: { component in
                let box = Unmanaged<ComponentBox>.fromOpaque(component).takeUnretainedValue()
                return MainActor.assumeIsolated { box.component.view }
            },
            set_prop: { component, name, json in
                let box = Unmanaged<ComponentBox>.fromOpaque(component).takeUnretainedValue()
                let name = String(cString: name)
                let value = jsonObject(json)
                MainActor.assumeIsolated { box.component.setProp(name, value) }
            },
            command: { component, name, json in
                let box = Unmanaged<ComponentBox>.fromOpaque(component).takeUnretainedValue()
                let name = String(cString: name)
                let args = jsonObject(json)
                MainActor.assumeIsolated { box.component.command(name, args) }
            },
            destroy: { component in
                Unmanaged<ComponentBox>.fromOpaque(component).release()
            },
            release_factory: { factory in
                Unmanaged<ComponentFactoryBox>.fromOpaque(factory!).release()
            }
        )
        var animated = FlowComponentAnimationCallbacks(
            set_number: { component, name, value in
                let box = Unmanaged<ComponentBox>.fromOpaque(component).takeUnretainedValue()
                let name = String(cString: name)
                MainActor.assumeIsolated { box.component.setAnimatedNumber(name, value) }
            },
            set_color: { component, name, argb in
                let box = Unmanaged<ComponentBox>.fromOpaque(component).takeUnretainedValue()
                let name = String(cString: name)
                MainActor.assumeIsolated { box.component.setAnimatedColor(name, argb) }
            }
        )
        flow_app_register_component_with_animation(app, name, factory, &callbacks, &animated)
    }
}

/// Hears a scroll view the host watches (`FlowAppView.watchScroll`) come and
/// go, on the main thread.
public protocol FlowScrollWatcher: AnyObject {
    /// The scroll view is there: at once when it already is, and again with a
    /// new handle when the app replaces the element or another app loads.
    @MainActor func onAttached(_ handle: FlowScrollHandle)
    /// The scroll view is gone (deleted, its `nativeID` changed or its app
    /// stopped): its handle is dead.
    @MainActor func onDetached()
}

/// A `<Scroll>` of the app, for native UI of the host that follows or drives
/// the app's scrolling in the frame of the scroll, without a round trip
/// through JS: a sheet under the content that the end of the content pulls
/// up, say. Both axes; lengths are points, offsets from the start of the
/// content. Main thread. The same API as Android's `FlowScrollHandle`.
///
/// Once the scroll view is deleted, loses its `nativeID` or its app stops,
/// `isAlive` is false, reads give 0 and the rest does nothing.
@MainActor
public final class FlowScrollHandle {
    private let handle: OpaquePointer

    init(_ handle: OpaquePointer) { self.handle = handle }

    deinit { flow_scroll_handle_free(handle) }

    /// Whether the scroll view is still the app's, with the watched `nativeID`.
    public var isAlive: Bool { flow_scroll_handle_is_alive(handle) }
    /// The horizontal offset.
    public var scrollX: CGFloat { flow_scroll_handle_scroll_x(handle) }
    /// The vertical offset.
    public var scrollY: CGFloat { flow_scroll_handle_scroll_y(handle) }
    /// The content's width (at least the viewport's).
    public var contentWidth: CGFloat { flow_scroll_handle_content_width(handle) }
    /// The content's height (at least the viewport's).
    public var contentHeight: CGFloat { flow_scroll_handle_content_height(handle) }
    /// The visible width.
    public var viewportWidth: CGFloat { flow_scroll_handle_viewport_width(handle) }
    /// The visible height.
    public var viewportHeight: CGFloat { flow_scroll_handle_viewport_height(handle) }
    /// The view the app's content is laid out in: the positions of the views
    /// inside are relative to it. `nil` once the scroll view is gone.
    public var contentView: UIView? { flow_scroll_handle_content_view(handle) }

    /// Scrolls by `dx`, `dy`, clamped to the content, as the user's scroll
    /// would (the app's `onScroll` hears it); `animated` uses UIKit's
    /// animation.
    public func scrollBy(dx: CGFloat, dy: CGFloat, animated: Bool) {
        flow_scroll_handle_scroll_by(handle, dx, dy, animated)
    }

    /// Ends a fling or an animated scroll where it is; nothing at rest.
    public func stopScrolling() { flow_scroll_handle_stop_scrolling(handle) }

    /// Calls `f(scrollX, scrollY, dx, dy)` on every offset change (`dx` /
    /// `dy` positive: the content moved left / up), in the frame of the
    /// scroll. Returns a function that stops it.
    @discardableResult
    public func onScroll(
        _ f: @escaping @MainActor (_ scrollX: CGFloat, _ scrollY: CGFloat, _ dx: CGFloat, _ dy: CGFloat) -> Void
    ) -> () -> Void {
        let box = Unmanaged.passRetained(ScrollListenerBox(f)).toOpaque()
        let id = flow_scroll_handle_on_scroll(
            handle,
            { context, x, y, dx, dy in
                let box = Unmanaged<ScrollListenerBox>.fromOpaque(context!).takeUnretainedValue()
                // flow calls it on the main thread.
                MainActor.assumeIsolated { box.onScroll(x, y, dx, dy) }
            },
            box,
            { context in Unmanaged<ScrollListenerBox>.fromOpaque(context!).release() }
        )
        return { [weak self] in
            guard let self else { return }
            flow_scroll_handle_remove_listener(self.handle, id)
        }
    }

    /// Calls `f(contentWidth, contentHeight)` when the content gets larger or
    /// smaller without a scroll. Returns a function that stops it.
    @discardableResult
    public func onContentSizeChange(
        _ f: @escaping @MainActor (_ contentWidth: CGFloat, _ contentHeight: CGFloat) -> Void
    ) -> () -> Void {
        let box = Unmanaged.passRetained(ContentSizeListenerBox(f)).toOpaque()
        let id = flow_scroll_handle_on_content_size_change(
            handle,
            { context, width, height in
                let box = Unmanaged<ContentSizeListenerBox>.fromOpaque(context!).takeUnretainedValue()
                MainActor.assumeIsolated { box.onChange(width, height) }
            },
            box,
            { context in Unmanaged<ContentSizeListenerBox>.fromOpaque(context!).release() }
        )
        return { [weak self] in
            guard let self else { return }
            flow_scroll_handle_remove_listener(self.handle, id)
        }
    }
}

private final class ScrollListenerBox {
    let onScroll: @MainActor (CGFloat, CGFloat, CGFloat, CGFloat) -> Void
    init(_ f: @escaping @MainActor (CGFloat, CGFloat, CGFloat, CGFloat) -> Void) { onScroll = f }
}

private final class ContentSizeListenerBox {
    let onChange: @MainActor (CGFloat, CGFloat) -> Void
    init(_ f: @escaping @MainActor (CGFloat, CGFloat) -> Void) { onChange = f }
}

/// Holds a scroll watcher for the C callbacks.
private final class ScrollWatcherBox {
    let watcher: FlowScrollWatcher
    init(_ watcher: FlowScrollWatcher) { self.watcher = watcher }
}

extension FlowAppView {
    /// Watches the app's `<Scroll>` whose `nativeID` is `nativeID`, for
    /// native UI of the host that follows or drives the app's scrolling in
    /// the frame of the scroll, without JS (a sheet under the content, say):
    /// `watcher` gets an `FlowScrollHandle` when the scroll view is there.
    /// With several of the same `nativeID`, the newest one is watched. One
    /// watcher per `nativeID`, retained until replaced; `nil` stops watching.
    public func watchScroll(_ nativeID: String, _ watcher: FlowScrollWatcher?) {
        guard let watcher else {
            return flow_app_watch_scroll(app, nativeID, nil, nil)
        }
        let box = Unmanaged.passRetained(ScrollWatcherBox(watcher)).toOpaque()
        var callbacks = FlowScrollWatcherCallbacks(
            on_attached: { context, handle in
                let box = Unmanaged<ScrollWatcherBox>.fromOpaque(context!).takeUnretainedValue()
                MainActor.assumeIsolated { box.watcher.onAttached(FlowScrollHandle(handle)) }
            },
            on_detached: { context in
                let box = Unmanaged<ScrollWatcherBox>.fromOpaque(context!).takeUnretainedValue()
                MainActor.assumeIsolated { box.watcher.onDetached() }
            },
            release: { context in Unmanaged<ScrollWatcherBox>.fromOpaque(context!).release() }
        )
        flow_app_watch_scroll(app, nativeID, box, &callbacks)
    }
}
