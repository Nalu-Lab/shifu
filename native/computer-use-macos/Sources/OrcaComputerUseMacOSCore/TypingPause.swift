import Foundation

/// Pause while the person types: the app an action aims at is the one in front (where the person's keys go) and the
/// person pressed a key in the last few seconds. The CLI asks (`typingState`, which resolves only the app) and waits
/// before it sends the action, like the idle gate, giving up with `user_active` if they keep typing. If they start
/// again after that, the helper's checks just before dispatch refuse the action outright (`user_active`, reason
/// `typing`); nothing is resent. Keys the helper posted itself (foreground typing goes through the HID tap, which the
/// input clock counts) are not the person's.
public enum TypingPause {
    /// The refusal when typing started after the CLI's wait (`reason: typing` in its details).
    public static let code = "user_active"
    /// How recent a key press makes the person "typing".
    public static let windowSeconds: Double = 3
    /// How far past the helper's last post a key still counts as that post (clock rounding only).
    public static let ownKeyTolerance: Double = 0.01

    /// When the helper last posted keys at the HID tap (Unix seconds).
    public struct OwnKeys: Equatable, Sendable {
        public let from: Double
        public let until: Double
        public init(from: Double, until: Double) {
            self.from = from
            self.until = until
        }
    }

    public enum Decision: Equatable, Sendable {
        case proceed
        /// `secondsSinceKey` is nil when the input clock could not be read: the target is in front, so the action
        /// waits rather than assume the person is not typing.
        case personTyping(secondsSinceKey: Double?)
    }

    public static func decide(targetPid: Int32, frontmostPid: Int32?, secondsSinceKey: Double?, own: OwnKeys?, now: Double,
                              window: Double = windowSeconds) -> Decision {
        // The person's keys go to the app in front; an action aimed elsewhere does not land in their typing.
        guard let frontmostPid, frontmostPid == targetPid else { return .proceed }
        guard let seconds = secondsSinceKey, seconds.isFinite else { return .personTyping(secondsSinceKey: nil) }
        guard seconds < window else { return .proceed }
        let lastKey = now - seconds
        // Both times come from this process, so the margin for the helper's own keys is small; past the last post
        // it is only clock rounding, since a key after it is the person's (and would be hidden for the whole window).
        // Tagging the helper's events (event source user data) cannot replace the window: the HID clock says only how
        // long ago the last key event was, not which event it was.
        if let own, lastKey >= own.from - 0.05, lastKey <= own.until + ownKeyTolerance { return .proceed }
        return .personTyping(secondsSinceKey: seconds)
    }
}
