/// Display screenshots and display zoom need a grant (phase 3, PR D). A whole-display picture discloses every app on
/// that display, so it is taken only with the granted apps' scope, include-only (`GrantScope.captureScope`); without
/// one, `get-desktop-state` returns displays and windows without pixels (`needs_grants`).
public enum DisplayCaptureSwitch {
    public enum Decision: Equatable, Sendable {
        case capture(GrantScope)
        case skipped
        /// No grant scope came with the request; the caller reads a single window instead.
        case needsGrants
    }

    public static func decide(scope: GrantScope?, noScreenshot: Bool) -> Decision {
        if noScreenshot { return .skipped }
        guard let scope else { return .needsGrants }
        return .capture(scope)
    }
}
