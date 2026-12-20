/// The apps a request may reach, as the relay passes them (`grantScope.bundleIds`) after checking the caller's grant
/// (phase 3, PR D). The relay sets it on every request but the handshake and replaces whatever a caller wrote there;
/// a request without it did not pass a current relay and is refused.
public struct GrantScope: Equatable, Sendable {
    /// Lowercased: bundle IDs compare without case, as `DisclosurePolicy.isBlocked` does.
    public let bundleIds: Set<String>
    /// Whether the grant includes the menu bar strip (`grantScope.menubar`, from `shifu computer request --menubar`):
    /// only then does `zoom --menubar` capture it. Missing means no.
    public let menubar: Bool

    public init(bundleIds: [String], menubar: Bool = false) {
        self.bundleIds = Set(bundleIds.map { $0.lowercased() })
        self.menubar = menubar
    }

    /// Whether an app with this bundle ID is inside the grant. An app without one never is.
    public func contains(bundleId: String?) -> Bool {
        guard let bundleId else { return false }
        return bundleIds.contains(bundleId.lowercased())
    }

    /// The running instances of the granted apps among `owners`: the include-only scope of a display capture
    /// (`DisclosurePolicy.CaptureScope.only`), taken from the capture engine's own window list at one moment.
    public func pids(of owners: [DisclosurePolicy.AppRef]) -> Set<Int32> {
        Set(owners.filter { contains(bundleId: $0.bundleId) }.map(\.pid))
    }

    /// The capture filter's scope for this grant.
    public func captureScope(engineWindows: [DisclosurePolicy.WindowRef]) -> DisclosurePolicy.CaptureScope {
        .only(pids: pids(of: engineWindows.compactMap(\.owner)))
    }

    /// The outcome of resolving the app a request names, inside the grant.
    public enum Resolution<App> {
        case app(App)
        /// Outside the grant, or not there and not named by a granted bundle ID: the two are not told apart, so a
        /// caller cannot learn which ungranted apps run (by pid, by name) from the errors.
        case outside
        /// Resolving failed for an app the query names by a granted bundle ID (not running, say): that error stands.
        case failed(Error)
    }

    /// Resolves `query` with `resolve` and keeps only what this grant allows; errors and ungranted apps alike are
    /// `.outside` unless the query is itself a granted bundle ID.
    public func resolve<App>(_ query: String, bundleId: (App) -> String?, using resolve: () throws -> App) -> Resolution<App> {
        do {
            let app = try resolve()
            return contains(bundleId: bundleId(app)) ? .app(app) : .outside
        } catch {
            return contains(bundleId: query.trimmingCharacters(in: .whitespacesAndNewlines)) ? .failed(error) : .outside
        }
    }

    /// What the helper refuses with when a request names an app outside the grant.
    public static let outsideCode = "grant_scope"
    /// What the helper refuses with when a request carries no scope (it did not pass a relay that checks grants).
    public static let missingCode = "grant_required"
}
