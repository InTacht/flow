import Foundation
import FlowEngine

/// Over-the-air updates of the app's code: signed packages (`flow publish`,
/// `.fpkg`) verified against the roots the app ships with
/// (`flow-roots.txt`, from flow.json `updater.packages.roots`).
///
/// Files, in `Application Support/flow-host/updates/`:
///
/// - `next.fpkg`: downloaded and verified, runs at the next launch;
/// - `trying.fpkg`: `next` once a launch runs it, until it proves healthy
///   (`healthyAfterSeconds` without a fatal error). It is then accepted (older
///   builds are refused from then on) and becomes `current`. Still there at a
///   launch, the last run crashed: it is deleted and the app goes back;
/// - `current.fpkg`: the package that last proved healthy.
///
/// Every package is verified again at every launch: signature, certificate
/// chain to a shipped root, revocations, file hashes and the rollback floor.
/// Anything refused falls back to the shipped bundle. The trust store's
/// state is in `Application Support/flow-host/trust/`.
///
/// The app drives it with `host.call` (`import { host } from "@intacht/flow"`):
///
/// - `await host.call("flow.updates.download", { url })`: downloads (HTTPS),
///   verifies and stages a package for the next launch; answers
///   `{ version, build }`;
/// - `await host.call("flow.updates.status")`:
///   `{ running, version, build, pending, enabled }`;
/// - `await host.call("flow.updates.revocations", { json })`: applies a
///   revocation list (`flow revoke`).
@MainActor
final class FlowUpdates {
    static let next = "next.fpkg"
    static let trying = "trying.fpkg"
    static let current = "current.fpkg"
    /// How long a package on trial runs without a fatal error before it is accepted.
    static let healthyAfterSeconds: UInt64 = 10

    private let dir: URL
    /// `nil` when the app ships no roots: no package ever runs.
    private let trust: FlowTrust?
    private var onTrial = false
    private var settled = false
    private var running: FlowPackage.Info?

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let root = support.appendingPathComponent("flow-host", isDirectory: true)
        dir = root.appendingPathComponent("updates", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let roots = Self.readRoots()
        var opened: FlowTrust?
        if !roots.isEmpty {
            do {
                let store = try FlowTrust(stateDirectory: root.appendingPathComponent("trust", isDirectory: true))
                for key in roots {
                    do { try store.addRoot(key) } catch { NSLog("flow: flow-roots.txt: %@", "\(error)") }
                }
                opened = store
            } catch {
                NSLog("flow: updates are off: %@", "\(error)")
            }
        }
        trust = opened
    }

    /// The roots in `flow-roots.txt`: one base64 key a line.
    private static func readRoots() -> [String] {
        guard let url = Bundle.main.url(forResource: "flow-roots", withExtension: "txt"),
              let text = try? String(contentsOf: url, encoding: .utf8)
        else { return [] }
        return text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !$0.hasPrefix("#") }
    }

    private func file(_ name: String) -> URL {
        dir.appendingPathComponent(name)
    }

    private func exists(_ url: URL) -> Bool {
        FileManager.default.fileExists(atPath: url.path)
    }

    /// The package to run, or `nil` for the shipped bundle.
    func launch() async -> FlowPackage? {
        guard trust != nil else { return nil }
        let fm = FileManager.default
        let trying = file(Self.trying)
        if exists(trying) {
            NSLog("flow: the last update crashed before it proved healthy: going back")
            try? fm.removeItem(at: trying)
        }
        let next = file(Self.next)
        if exists(next), (try? fm.moveItem(at: next, to: trying)) != nil {
            if let package = await verify(trying) {
                onTrial = true
                running = package.info
                NSLog("flow: trying update %@ (build %llu)", package.info.version, package.info.build)
                return package
            }
            try? fm.removeItem(at: trying)
        }
        let current = file(Self.current)
        if exists(current) {
            if let package = await verify(current) {
                running = package.info
                return package
            }
            try? fm.removeItem(at: current)
        }
        return nil
    }

    /// Verifies without accepting; `nil` (logged) when refused.
    private func verify(_ url: URL) async -> FlowPackage? {
        guard let trust else { return nil }
        do {
            let package = try await trust.verifyPackage(at: url)
            guard package.info.id == Bundle.main.bundleIdentifier else {
                NSLog("flow: %@ is for %@, not this app: refused", url.lastPathComponent, package.info.id)
                return nil
            }
            return package
        } catch {
            NSLog("flow: %@ refused: %@", url.lastPathComponent, "\(error)")
            return nil
        }
    }

    /// The package `launch` picked started.
    func started() {
        guard onTrial else { return }
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: Self.healthyAfterSeconds * 1_000_000_000)
            await healthy()
        }
    }

    /// A fatal error. True when a package on trial failed and the shipped
    /// bundle should run now.
    func failed() -> Bool {
        guard onTrial, !settled else { return false }
        settled = true
        running = nil
        NSLog("flow: the update failed on trial: going back to the shipped app")
        try? FileManager.default.removeItem(at: file(Self.trying))
        return true
    }

    private func healthy() async {
        guard !settled, let trust else { return }
        settled = true
        let fm = FileManager.default
        let trying = file(Self.trying)
        let current = file(Self.current)
        do {
            // Verified again and accepted under the store's lock, so a
            // revocation since launch still wins.
            let package = try await trust.verifyPackage(at: trying)
            try trust.acceptPackage(package)
            try? fm.removeItem(at: current)
            try fm.moveItem(at: trying, to: current)
            NSLog("flow: update %@ (build %llu) proved healthy", package.info.version, package.info.build)
        } catch {
            NSLog("flow: cannot accept the update: %@", "\(error)")
            try? fm.removeItem(at: trying)
        }
    }

    /// The app's `flow.updates.*` calls.
    func register(_ app: FlowAppView) {
        app.handle("flow.updates.status") { [weak self] _ in
            guard let self else { return nil }
            let running = self.running
            return [
                "enabled": self.trust != nil,
                "running": running == nil ? "bundle" : "package",
                "version": running.map { $0.version as Any } ?? NSNull(),
                "build": running.map { NSNumber(value: $0.build) as Any } ?? NSNull(),
                "pending": self.exists(self.file(Self.next)),
            ] as [String: Any]
        }
        app.handle("flow.updates.download") { [weak self] data in
            guard let self else { return nil }
            return try await self.download((data as? [String: Any])?["url"] as? String)
        }
        app.handle("flow.updates.revocations") { [weak self] data in
            guard let trust = self?.trust else {
                throw HostError("ERR_FLOW_UPDATES_OFF: the app ships no roots")
            }
            guard let json = (data as? [String: Any])?["json"] as? String else {
                throw HostError("ERR_FLOW_REVOCATIONS_REFUSED: no json")
            }
            do {
                try trust.updateRevocations(json)
            } catch {
                throw HostError("ERR_FLOW_REVOCATIONS_REFUSED: \(error)")
            }
            return nil
        }
    }

    /// Downloads to a temporary file, verifies it and makes it `next.fpkg`.
    private func download(_ address: String?) async throws -> Any? {
        guard trust != nil else {
            throw HostError("ERR_FLOW_UPDATES_OFF: the app ships no roots (flow.json updater.packages.roots)")
        }
        guard let address, let url = URL(string: address), url.scheme == "https" || isDebugHTTP(url) else {
            throw HostError("ERR_FLOW_UPDATE_URL: an https:// url is needed")
        }
        let (downloaded, response) = try await URLSession.shared.download(from: url)
        let fm = FileManager.default
        let part = file("download.part")
        try? fm.removeItem(at: part)
        try fm.moveItem(at: downloaded, to: part)
        if let http = response as? HTTPURLResponse, http.statusCode != 200 {
            try? fm.removeItem(at: part)
            throw HostError("HTTP \(http.statusCode)")
        }
        guard let package = await verify(part) else {
            try? fm.removeItem(at: part)
            throw HostError("ERR_FLOW_PACKAGE_REFUSED: the package does not verify (see the log)")
        }
        let next = file(Self.next)
        try? fm.removeItem(at: next)
        try fm.moveItem(at: part, to: next)
        return ["version": package.info.version, "build": NSNumber(value: package.info.build)] as [String: Any]
    }

    private func isDebugHTTP(_ url: URL) -> Bool {
        #if DEBUG
        return url.scheme == "http"
        #else
        return false
        #endif
    }
}

/// An error the app's call is rejected with.
struct HostError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
