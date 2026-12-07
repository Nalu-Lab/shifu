import Foundation

/// Apps an agent may not operate. Password managers and Shifu itself stay out of reach entirely (no reads, no
/// screenshots, not listed). Security and consent prompts and System Settings may be read in the background, so an
/// agent can tell the person what is waiting for them, but they take no input and are never brought forward.
public enum AppProtection: Equatable, Sendable {
    /// Password stores: refused for every request (`app_blocked`).
    case blocked
    /// System password, authorization and consent prompts, and System Settings (`security_prompt_protected`).
    case securityPrompt
    /// Shifu's desktop app (every build) and its computer-use helper (`shifu_protected`): an agent must not press
    /// Approve, Resume or anything else in the windows that govern it, nor read or capture them (the watch panel
    /// shows every conversation's screenshots).
    case shifu

    /// Password managers (and Apple's own password stores).
    public static let blockedBundleIds: Set<String> = [
        "com.1password.1password",
        "com.1password.safari",
        "com.bitwarden.desktop",
        "com.dashlane.dashlanephonefinal",
        "com.lastpass.LastPass",
        "com.nordsec.nordpass",
        "me.proton.pass.electron",
        "me.proton.pass.catalyst",
        "com.apple.keychainaccess",
        "com.apple.Passwords",
    ]

    /// Processes that draw macOS password, authorization and consent prompts. Any window of theirs is such a prompt.
    public static let promptAgentBundleIds: Set<String> = [
        // Administrator password and keychain access prompts ("… wants to make changes", "… wants to use your keychain").
        "com.apple.SecurityAgent",
        // Touch ID / password sheets of LocalAuthentication (coreautha.bundle).
        "com.apple.LocalAuthentication.UIAgent",
        // Privacy (TCC) consent prompts: "… would like to access …".
        "com.apple.tcc.AuthorizationPromptService",
        // CFUserNotification alerts, which older TCC prompts and many system confirmations use.
        "com.apple.UserNotificationCenter",
        // "… would like to control this computer using accessibility features".
        "com.apple.accessibility.universalAccessAuthWarn",
        // Gatekeeper's "Are you sure you want to open …?" and other Launch Services confirmations.
        "com.apple.coreservices.uiagent",
        // Passwords for network volumes.
        "com.apple.NetAuthAgent",
    ]

    /// Their executable names, for windows whose owner has no bundle ID that can be looked up (another user's process).
    public static let promptAgentProcessNames: Set<String> = [
        "SecurityAgent", "coreautha", "AuthorizationPromptService", "UserNotificationCenter",
        "universalAccessAuthWarn", "CoreServicesUIAgent", "NetAuthAgent",
    ]

    /// System Settings: its privacy, security, login-password and sharing panes are where permissions are granted.
    /// The whole app is protected, since the panes run in one window and are told apart only by localized titles.
    public static let systemSettingsBundleId = "com.apple.systempreferences"

    public static let shifuBundleIdPrefix = "dev.longado.shifu"

    public static func classify(bundleId: String?) -> AppProtection? {
        guard let bundleId = bundleId?.trimmingCharacters(in: .whitespacesAndNewlines), !bundleId.isEmpty else { return nil }
        let lowered = bundleId.lowercased()
        if blockedBundleIds.contains(where: { $0.lowercased() == lowered }) { return .blocked }
        if lowered == systemSettingsBundleId || promptAgentBundleIds.contains(where: { $0.lowercased() == lowered }) {
            return .securityPrompt
        }
        if lowered == shifuBundleIdPrefix || lowered.hasPrefix(shifuBundleIdPrefix + ".") { return .shifu }
        return nil
    }

    /// Whether an on-screen window belongs to a password, authorization or consent prompt (not System Settings).
    public static func isPromptAgent(bundleId: String?, processName: String?) -> Bool {
        if let bundleId, promptAgentBundleIds.contains(where: { $0.caseInsensitiveCompare(bundleId) == .orderedSame }) { return true }
        if let processName, promptAgentProcessNames.contains(processName) { return true }
        return false
    }

    /// Whether reads (trees, screenshots, window lists) are refused too, and the app is left out of `listApps`.
    public var refusesReads: Bool { self == .blocked || self == .shifu }

    /// Requests that send input or bring a window forward. Reads in the background are not among them.
    public static let inputMethods: Set<String> = [
        "click", "performSecondaryAction", "setValue", "typeText", "pressKey", "hotkey", "pasteText", "scroll", "drag",
    ]

    public static func isInput(method: String, restoreWindow: Bool, briefForeground: Bool) -> Bool {
        inputMethods.contains(method) || restoreWindow || briefForeground
    }

    /// The refusal for `method` on an app with this protection, or nil when the request may go ahead.
    public func refusal(method: String, restoreWindow: Bool = false, briefForeground: Bool = false) -> (code: String, message: String)? {
        switch self {
        case .blocked:
            return ("app_blocked", "this app holds passwords and is blocked for safety")
        case .securityPrompt where AppProtection.isInput(method: method, restoreWindow: restoreWindow, briefForeground: briefForeground):
            return ("security_prompt_protected", "this is a macOS security or consent prompt, or System Settings; agents may read it in the background but never send it input or bring it forward. Ask the person to handle it")
        case .shifu:
            return ("shifu_protected", "this is Shifu's own window; agents may not read, capture or operate it. Ask the person to use it")
        default:
            return nil
        }
    }
}

/// Whether a password or consent prompt is on screen, for foreground input (system-level keys and clicks could land
/// in it). A window list WindowServer did not supply is `unknown`, which blocks foreground input like a prompt does.
public enum PromptCheck {
    public struct Window: Equatable {
        public var bundleId: String?
        public var ownerName: String?
        public var alpha: Double
        public var size: CGSize

        public init(bundleId: String?, ownerName: String?, alpha: Double, size: CGSize) {
            self.bundleId = bundleId
            self.ownerName = ownerName
            self.alpha = alpha
            self.size = size
        }
    }

    public enum Outcome: Equatable { case none, prompt(String), unknown }

    public struct Refusal: Error, CustomStringConvertible, Equatable {
        public let message: String
        public var description: String { message }
    }

    public static let code = "security_prompt_protected"

    /// `windows` nil: the on-screen list could not be read.
    public static func scan(_ windows: [Window]?) -> Outcome {
        guard let windows else { return .unknown }
        for window in windows {
            // Agents keep invisible helper windows; only a visible window of some size is a prompt.
            guard window.alpha > 0, window.size.width >= 40, window.size.height >= 40 else { continue }
            if AppProtection.isPromptAgent(bundleId: window.bundleId, processName: window.ownerName) {
                return .prompt(window.bundleId ?? window.ownerName ?? "unknown owner")
            }
        }
        return .none
    }

    /// Throws unless the check found no prompt. `during` says what would be held back ("typing", "this action").
    public static func validateForegroundInput(_ outcome: Outcome, during: String) throws {
        switch outcome {
        case .none: return
        case .prompt(let owner):
            throw Refusal(message: "a macOS password or consent prompt (\(owner)) is on screen; \(during) was not sent. Ask the person to answer it")
        case .unknown:
            throw Refusal(message: "the on-screen windows could not be listed, so a password or consent prompt cannot be ruled out; \(during) was not sent")
        }
    }
}
