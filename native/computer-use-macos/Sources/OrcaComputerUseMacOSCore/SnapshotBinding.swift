import Foundation

/// Whose snapshots, capture IDs and delivered baselines a request sees: the caller's session (or worktree) within
/// its grant. The relay sets `grantNamespace` from the token whose grant it checked, so two launches that pick the
/// same conversation or session name never share a cache entry; only the relay writes it.
public enum SnapshotNamespace {
    public static func of(grant: String?, session: String?, worktree: String?) -> String {
        let own: String
        if let session, !session.isEmpty {
            own = "session:\(session)"
        } else if let worktree, !worktree.isEmpty {
            own = "worktree:\(worktree)"
        } else {
            own = "default"
        }
        guard let grant, !grant.isEmpty else { return own }
        return "grant:\(grant)/\(own)"
    }
}

/// Element indexes belong to the snapshot the caller read them from. When a request names that snapshot, the
/// helper uses its indexes only if the window the request resolves to still has that snapshot as its latest one in
/// the caller's session: a read the caller has not seen yet (a pipelined request, an action's internal re-read)
/// cannot move an index onto another control.
public enum SnapshotBinding {
    public enum Baseline<Snapshot> {
        /// Check the indexes against this snapshot (none: there is nothing to check them against).
        case use(Snapshot?)
        /// Refuse the request with this message.
        case refuse(String)
    }

    /// The snapshot to check indexes against. Without a requested ID, the selector's own cache entry, as before. With
    /// one, the resolved window's latest snapshot in this session, which must be the requested one: the selector's
    /// entry can lag behind it (an action's read-back refreshes the window's entry, not the window-index one).
    public static func baseline<Snapshot>(
        requested: String?, selectorEntry: Snapshot?, windowEntry: Snapshot?, id: (Snapshot) -> String
    ) -> Baseline<Snapshot> {
        guard let requested else { return .use(selectorEntry) }
        if let windowEntry, id(windowEntry) == requested { return .use(windowEntry) }
        return .refuse("element indexes from snapshot \(requested) no longer match this window's latest snapshot in this session; read the window again and use the new snapshot ID and indexes")
    }

    /// The snapshot ID a second read of the same action binds to (the read after a --restore-window raise). The
    /// first read checked the caller's snapshot and became the window's latest itself, so the second one is checked
    /// against that read: the caller's indexes then still hold only if nothing changed across both reads.
    public static func rescan(requested: String?, firstRead: String) -> String? {
        requested == nil ? nil : firstRead
    }

    /// The snapshot the caller's indexes were read from. Without a requested ID, the selector's cache entry, as
    /// before. With one, only the snapshot the caller named: the selector's entry may be a read the caller never
    /// received, or empty when the window was read by another selector (by ID, then acted on by index).
    public static func referenced<Snapshot>(
        requested: String?, selectorEntry: Snapshot?, bound: Snapshot?, id: (Snapshot) -> String
    ) -> Snapshot? {
        guard let requested else { return selectorEntry }
        guard let bound, id(bound) == requested else { return nil }
        return bound
    }

    /// The element the caller saw at `index` (indexed type-text compares it with the element there now): from the
    /// snapshot it named, wherever that read was cached (by window ID, then typed by window index), else from the
    /// selector's own entry.
    public static func priorElement<Snapshot, Element>(
        index: Int, requested: String?, selectorEntry: () throws -> Snapshot?, session: (String) -> Snapshot?,
        id: (Snapshot) -> String, element: (Snapshot, Int) -> Element?
    ) rethrows -> Element? {
        let selector = try selectorEntry()
        return referenced(requested: requested, selectorEntry: selector, bound: requested.flatMap(session), id: id)
            .flatMap { element($0, index) }
    }

    /// The snapshot an action's reply may describe its tree as a change from: the one the caller's indexes refer
    /// to, which it has seen. With no bound snapshot the reply has a full tree.
    public static func diffBaseline<Snapshot>(
        requested: String?, selectorEntry: Snapshot?, bound: Snapshot?, id: (Snapshot) -> String
    ) -> Snapshot? {
        referenced(requested: requested, selectorEntry: selectorEntry, bound: bound, id: id)
    }
}
