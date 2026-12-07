import Foundation

/// Which apps a display screenshot and the desktop window list leave out.
///
/// A display capture shows every window on that display, so it is a disclosure in its own right: the windows of
/// blocked apps (password managers) and of this helper are kept out of both the image and the metadata. When the
/// capture engine cannot be told to leave one of them out, the screenshot is refused rather than taken another way.
public struct DisclosurePolicy: Sendable {
    /// Password managers. Window reads and input refuse these apps too.
    public static let blockedBundleIds: Set<String> = [
        "com.1password.1password",
        "com.1password.safari",
        "com.bitwarden.desktop",
        "com.dashlane.dashlanephonefinal",
        "com.lastpass.lastpass",
        "com.nordsec.nordpass",
        "me.proton.pass.electron",
        "me.proton.pass.catalyst",
    ]

    public struct AppRef: Equatable, Hashable, Sendable {
        public let pid: Int32
        public let bundleId: String?
        public init(pid: Int32, bundleId: String?) {
            self.pid = pid
            self.bundleId = bundleId
        }
    }

    /// One window the capture engine can name, with its owner when the engine knows it.
    public struct WindowRef: Equatable, Sendable {
        public let id: UInt32
        public let owner: AppRef?
        public init(id: UInt32, owner: AppRef?) {
            self.id = id
            self.owner = owner
        }
    }

    /// What a capture may show. Today every capture is `.allExcept` (everything but the excluded apps). Phase 3
    /// grants pass `.only` with the granted app instances.
    public enum CaptureScope: Equatable, Sendable {
        case allExcept
        case only(pids: Set<Int32>)
    }

    public let ownPid: Int32
    public let ownBundleId: String?

    public init(ownPid: Int32, ownBundleId: String?) {
        self.ownPid = ownPid
        self.ownBundleId = ownBundleId
    }

    public static func isBlocked(bundleId: String?) -> Bool {
        guard let bundleId else { return false }
        return blockedBundleIds.contains(bundleId.lowercased())
    }

    /// The one place that decides what a desktop observation leaves out. Phase 3 grants add "apps outside the
    /// task's grant" here, so the image, the window list and the capture check all follow the same rule.
    public func excludes(_ app: AppRef) -> Bool {
        if app.pid == ownPid { return true }
        if let own = ownBundleId, let bundle = app.bundleId, bundle.caseInsensitiveCompare(own) == .orderedSame {
            return true
        }
        // The apps whose window reads are refused (password stores, Apple Passwords, Keychain Access, Shifu itself)
        // are left out of the desktop too: their titles, owners and window IDs would otherwise show there.
        return Self.isBlocked(bundleId: app.bundleId) || AppProtection.classify(bundleId: app.bundleId)?.refusesReads == true
    }

    /// The front app as the desktop state reports it: nil when it is one the policy leaves out.
    public func shownFrontmost(_ app: AppRef?) -> AppRef? {
        guard let app, !excludes(app) else { return nil }
        return app
    }

    /// The capture filter, the one seam between policy and capture engine: the windows a capture may include.
    /// The filter is include-only, built from the engine's window list at one moment, so a window that opens
    /// afterwards (a blocked app's included) cannot appear. A window whose owner the engine does not know is left
    /// out, since the policy cannot clear it. Excluded apps stay out under every scope.
    public func shownWindows(scope: CaptureScope = .allExcept, engineWindows: [WindowRef]) -> [UInt32] {
        engineWindows.compactMap { window in
            guard let owner = window.owner, !excludes(owner) else { return nil }
            if case let .only(allowed) = scope, !allowed.contains(owner.pid) { return nil }
            return window.id
        }
    }
}
