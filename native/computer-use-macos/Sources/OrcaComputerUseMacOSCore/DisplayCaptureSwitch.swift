/// Display screenshots ship switched off. A whole-display picture discloses every app on that display, so it waits
/// for per-task grants (phase 3, PR D), which turn this one switch on and pass the granted apps to
/// `DisclosurePolicy.shownWindows`. Until then `get-desktop-state` returns displays and windows without pixels.
public enum DisplayCaptureSwitch {
    public static let enabledUntilGrants = false

    public enum Decision: Equatable, Sendable {
        case capture
        case skipped
        /// Off until grants exist; the caller reads a single window instead.
        case needsGrants
    }

    public static func decide(enabled: Bool = enabledUntilGrants, noScreenshot: Bool) -> Decision {
        if noScreenshot { return .skipped }
        return enabled ? .capture : .needsGrants
    }
}
