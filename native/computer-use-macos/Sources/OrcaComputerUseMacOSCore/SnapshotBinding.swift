import Foundation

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

    /// The snapshot an action's reply may describe its tree as a change from. Without a requested ID, the selector's
    /// cache entry, as before. With one, only the snapshot the caller named, which it has seen; the selector's entry
    /// may be a pre-action read the caller never received, and with no bound snapshot the reply has a full tree.
    public static func diffBaseline<Snapshot>(
        requested: String?, selectorEntry: Snapshot?, bound: Snapshot?, id: (Snapshot) -> String
    ) -> Snapshot? {
        guard let requested else { return selectorEntry }
        guard let bound, id(bound) == requested else { return nil }
        return bound
    }
}
