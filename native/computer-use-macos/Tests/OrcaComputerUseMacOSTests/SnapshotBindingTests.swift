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
}
