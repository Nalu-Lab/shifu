import XCTest
@testable import OrcaComputerUseMacOSCore

final class SnapshotBindingTests: XCTestCase {
    private func baseline(_ requested: String?, selector: String?, window: String?) -> String? {
        switch SnapshotBinding.baseline(requested: requested, selectorEntry: selector, windowEntry: window, id: { $0 }) {
        case .use(let snapshot): return snapshot ?? "none"
        case .refuse: return nil
        }
    }

    func testWithoutASnapshotIdTheSelectorsEntryIsUsedAsBefore() {
        XCTAssertEqual(baseline(nil, selector: "a", window: "b"), "a")
        XCTAssertEqual(baseline(nil, selector: nil, window: nil), "none")
    }

    func testTheSnapshotTheCallerReadIsAccepted() {
        XCTAssertEqual(baseline("a", selector: "a", window: "a"), "a")
    }

    func testAnUnseenNewerSnapshotOrNoneIsRefused() {
        XCTAssertNil(baseline("a", selector: "a", window: "b"))
        XCTAssertNil(baseline("a", selector: nil, window: nil))
    }

    /// Read by window index (snapshot r1), click index 3 with r1: the click's pre-action read stores p under the
    /// window-index key and its read-back r2 (by window ID) under the window's own key. A second indexed action by
    /// window index with r2 binds to the window's latest snapshot, not the lagging window-index entry.
    func testConsecutiveIndexedActionsThroughAWindowIndex() {
        XCTAssertEqual(baseline("r1", selector: "r1", window: "r1"), "r1")
        XCTAssertEqual(baseline("r2", selector: "p", window: "r2"), "r2")
        XCTAssertNil(baseline("p", selector: "p", window: "r2"))
    }

    /// A helper's snapshot cache for one window, as far as binding goes: each read checks the requested snapshot
    /// against the window's latest and the element at the index, then becomes the latest itself.
    private final class Window {
        var latest: (id: String, element: String)
        var element: String
        var reads = 0
        init(latest: (String, String), element: String) { self.latest = latest; self.element = element }
        struct Refused: Error {}
        func read(requested: String?) throws -> String {
            if case .refuse = SnapshotBinding.baseline(requested: requested, selectorEntry: latest.id, windowEntry: latest.id, id: { $0 }) { throw Refused() }
            guard latest.element == element else { throw Refused() }
            reads += 1
            latest = ("read\(reads)", element)
            return latest.id
        }
    }

    /// An indexed click under --restore-window reads the window, raises it, and reads it again (`GuardedClick`): the
    /// second read binds to the first one, so an unchanged target gets exactly one click and a changed one none.
    func testAClickThatRaisesTheWindowKeepsTheCallersBaselineAcrossBothReads() throws {
        for changes in [false, true] {
            let window = Window(latest: ("caller", "Save"), element: "Save")
            var clicks = 0
            let scan = { (_: Bool, pinned: String?) throws -> String in
                try window.read(requested: pinned.map { SnapshotBinding.rescan(requested: "caller", firstRead: $0)! } ?? "caller")
            }
            let attempt = Result { try GuardedClick.perform(isStopped: { false }, scan: scan, raise: { _ in if changes { window.element = "Delete" } }) { _ in clicks += 1 } }
            XCTAssertEqual(clicks, changes ? 0 : 1, "changed: \(changes)")
            if changes { XCTAssertThrowsError(try attempt.get()) }
        }
        // Binding the second read to the caller's snapshot again would refuse even an unchanged target.
        let window = Window(latest: ("caller", "Save"), element: "Save")
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: { false }, scan: { _, _ in try window.read(requested: "caller") }, raise: { _ in }) { _ in })
        XCTAssertNil(SnapshotBinding.rescan(requested: nil, firstRead: "read1"))
    }

    /// The second action's reply describes its tree relative to r2, which the caller received, never to the
    /// window-index entry p it did not; without the bound snapshot it gets a full tree.
    func testAnActionsTreeDiffIsRelativeToTheSnapshotTheCallerNamed() {
        let diff = { (requested: String?, selector: String?, bound: String?) in
            SnapshotBinding.diffBaseline(requested: requested, selectorEntry: selector, bound: bound, id: { $0 })
        }
        XCTAssertEqual(diff("r2", "p", "r2"), "r2")
        XCTAssertNil(diff("r2", "p", nil))
        XCTAssertNil(diff("r2", "p", "p"))
        XCTAssertEqual(diff(nil, "p", nil), "p")
    }

    /// Indexed type_text compares the element at the index now with the one the caller saw (`CFEqual`). Read by
    /// window ID, then typed by window index: the window-index entry is empty, so the element the caller saw comes
    /// from the snapshot it named; a different element at the index is still refused.
    func testIndexedTypingReadByWindowIdThenTypedByWindowIndex() {
        struct Snap { let id: String; let elements: [Int: String] }
        let read = Snap(id: "r1", elements: [3: "name field"])
        var cache: [String: Snap] = ["windowId:42": read]
        let session = { (id: String) in cache.values.first { $0.id == id } }
        // The lookup typeText itself uses.
        let prior = { (requested: String?, selector: String) in
            SnapshotBinding.priorElement(index: 3, requested: requested, selectorEntry: { cache[selector] }, session: session,
                                         id: { $0.id }, element: { $0.elements[$1] })
        }
        // The window's latest snapshot is r1, so the binding accepts it.
        XCTAssertEqual(baseline("r1", selector: nil, window: "r1"), "r1")
        let typeInto = { (now: String) -> Bool in prior("r1", "windowIndex:0").map { $0 == now } ?? false }
        XCTAssertTrue(typeInto("name field"), "a valid target was refused")
        XCTAssertFalse(typeInto("password hint"), "another element at the index was accepted")
        // Without a snapshot ID, the selector's own entry as before: none for this selector, so it is refused.
        XCTAssertNil(prior(nil, "windowIndex:0"))
        cache["windowIndex:0"] = Snap(id: "r0", elements: [3: "name field"])
        XCTAssertEqual(prior(nil, "windowIndex:0"), "name field")
        // A named snapshot that is not the one found is no reference.
        XCTAssertNil(SnapshotBinding.referenced(requested: "r9", selectorEntry: read, bound: read, id: { $0.id }))
    }
}
