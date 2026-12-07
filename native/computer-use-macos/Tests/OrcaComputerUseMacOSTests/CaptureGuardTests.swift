import CoreGraphics
import XCTest
@testable import OrcaComputerUseMacOSCore

final class CaptureStoreTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_000)
    private func record(_ namespace: String = "a", at date: Date? = nil) -> CaptureRecord {
        CaptureRecord(namespace: namespace, createdAt: date ?? start, windows: [], subjectWindow: 10)
    }

    func testAnIdIsGoodForOneActionWithinItsLifetime() {
        var store = CaptureStore()
        store.register(record(), id: "cap_1")
        XCTAssertEqual(try store.redeem("cap_1", namespace: "a", now: start.addingTimeInterval(59)).get(), record())
        XCTAssertEqual(store.redeem("cap_1", namespace: "a", now: start.addingTimeInterval(59)), .failure(.used))
    }

    func testUnknownExpiredAndOtherSessionsAreRefused() {
        var store = CaptureStore()
        store.register(record(), id: "cap_1")
        store.register(record(), id: "cap_2")
        XCTAssertEqual(store.redeem("cap_nope", namespace: "a", now: start), .failure(.unknown))
        XCTAssertEqual(store.redeem("cap_1", namespace: "b", now: start), .failure(.unknown))
        XCTAssertEqual(store.redeem("cap_2", namespace: "a", now: start.addingTimeInterval(60.5)), .failure(.expired))
        // An expired ID stays spent.
        XCTAssertEqual(store.redeem("cap_2", namespace: "a", now: start.addingTimeInterval(61)), .failure(.used))
        // The other session's attempt did not spend the first ID.
        XCTAssertNoThrow(try store.redeem("cap_1", namespace: "a", now: start).get())
    }

    func testOldEntriesAreForgottenAndTheStoreStaysBounded() {
        var store = CaptureStore()
        store.register(record(), id: "old")
        store.register(record(at: start.addingTimeInterval(CaptureStore.retention + 1)), id: "new")
        XCTAssertEqual(store.count, 1)
        XCTAssertEqual(store.redeem("old", namespace: "a", now: start.addingTimeInterval(CaptureStore.retention + 1)), .failure(.unknown))
        for n in 0..<(CaptureStore.capacity + 10) {
            store.register(record(at: start.addingTimeInterval(CaptureStore.retention + 2)), id: "n\(n)")
        }
        XCTAssertEqual(store.count, CaptureStore.capacity)
    }

    /// A display screenshot's or display zoom's ID shows a window's pixels that may sit over another window, so no
    /// input is aimed by it: click, scroll and drag all redeem through `redeem` and all hear the same refusal. A
    /// window capture's ID is unaffected.
    func testADisplayCaptureIdNeverAimsInput() {
        var store = CaptureStore()
        store.registerDisplay(namespace: "a", createdAt: start, id: "cap_screen")
        store.registerDisplay(namespace: "a", createdAt: start, id: "cap_zoom")
        store.register(record(), id: "cap_window")
        for id in ["cap_screen", "cap_zoom"] {
            for _ in ["click", "scroll", "drag"] {
                let refused = store.redeem(id, namespace: "a", now: start.addingTimeInterval(1))
                XCTAssertEqual(refused, .failure(.display))
                guard case let .failure(failure) = refused else { continue }
                XCTAssertEqual(failure.code, "display_capture_not_actionable")
                XCTAssertTrue(failure.hint.contains("Observe the target window"))
            }
            // Another session does not learn that it exists.
            XCTAssertEqual(store.redeem(id, namespace: "b", now: start), .failure(.unknown))
        }
        XCTAssertEqual(try store.redeem("cap_window", namespace: "a", now: start.addingTimeInterval(1)).get(), record())
        XCTAssertEqual(CaptureRedeemFailure.used.code, "stale_capture")
    }

    func testNewIdsAreDistinctAndShort() {
        let ids = Set((0..<100).map { _ in CaptureStore.newId() })
        XCTAssertEqual(ids.count, 100)
        XCTAssertTrue(ids.allSatisfy { $0.hasPrefix("cap_") && $0.count == 20 })
    }
}

final class CaptureCoverCheckTests: XCTestCase {
    let target = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: 100, y: 100, width: 800, height: 600))
    let point = CGPoint(x: 400, y: 300)

    func testUnchangedScreenPasses() {
        let other = CaptureWindow(id: 20, pid: 200, layer: 0, frame: CGRect(x: 1000, y: 0, width: 200, height: 200))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [other, target], current: [other, target], target: 10, points: [point]), .unchanged)
    }

    func testMovedResizedOrClosedTargetIsStale() {
        let moved = CaptureWindow(id: 10, pid: 100, layer: 0, frame: target.frame.offsetBy(dx: 5, dy: 0))
        let nudged = CaptureWindow(id: 10, pid: 100, layer: 0, frame: target.frame.offsetBy(dx: 1, dy: 1))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [moved], target: 10, points: [point]), .targetMoved)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [nudged], target: 10, points: [point]), .unchanged)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [], target: 10, points: [point]), .targetGone)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [], current: [target], target: 10, points: [point]), .targetNotInCapture)
    }

    func testANewSheetOverThePointIsStale() {
        let sheet = CaptureWindow(id: 11, pid: 100, layer: 0, frame: CGRect(x: 300, y: 120, width: 300, height: 250))
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [sheet, target], target: 10, points: [point]),
            .covered(by: 11, point: point)
        )
        // A new window elsewhere does not matter.
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [sheet, target], target: 10, points: [CGPoint(x: 150, y: 650)]),
            .unchanged
        )
        // Nor does a window below the target.
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [target, sheet], target: 10, points: [point]), .unchanged)
    }

    /// Coordinate scrolls take the same check as clicks: a sheet that slid over the scroll point refuses it.
    func testASheetOverAScrollPointBeforeDispatchIsStale() {
        let sheet = CaptureWindow(id: 17, pid: 100, layer: 0, frame: CGRect(x: 200, y: 100, width: 600, height: 400))
        let scrollPoint = CGPoint(x: 500, y: 450)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [target], target: 10, points: [scrollPoint]), .unchanged)
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [sheet, target], target: 10, points: [scrollPoint]),
            .covered(by: 17, point: scrollPoint)
        )
    }

    /// An element without an AX press is clicked (or scrolled) at its centre; that pixel fallback is checked
    /// against the stacking order of the read the index came from.
    func testAnElementClickedByPixelIsRefusedWhenANewSheetCoversItsCentre() {
        let button = CGRect(x: 380, y: 260, width: 80, height: 24)
        let centre = CaptureCoverCheck.elementCenter(localFrame: button, windowFrame: target.frame)
        XCTAssertEqual(centre, CGPoint(x: 520, y: 372))
        let sheet = CaptureWindow(id: 18, pid: 100, layer: 0, frame: CGRect(x: 250, y: 120, width: 500, height: 320))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [sheet, target], target: 10, points: [centre]), .covered(by: 18, point: centre))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [target], current: [target], target: 10, points: [centre]), .unchanged)
    }

    func testAWindowThatWasAlreadyOverThePointIsNotNew() {
        let popover = CaptureWindow(id: 12, pid: 100, layer: 3, frame: CGRect(x: 350, y: 250, width: 100, height: 100))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [popover, target], current: [popover, target], target: 10, points: [point]), .unchanged)
        // The same window moving over the point counts as new coverage.
        let elsewhere = CaptureWindow(id: 12, pid: 100, layer: 3, frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [elsewhere, target], current: [popover, target], target: 10, points: [point]),
            .covered(by: 12, point: point)
        )
    }

    func testAWindowThatTurnsOpaqueOrSlidesOverThePointIsNew() {
        let clear = CaptureWindow(id: 20, pid: 300, layer: 0, frame: CGRect(x: 350, y: 250, width: 100, height: 100), alpha: 0)
        let opaque = CaptureWindow(id: 20, pid: 300, layer: 0, frame: clear.frame, alpha: 1)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [clear, target], current: [opaque, target], target: 10, points: [point]), .covered(by: 20, point: point))
        // Within the frame tolerance, but its edge now crosses the point.
        let beside = CaptureWindow(id: 21, pid: 300, layer: 0, frame: CGRect(x: 401, y: 250, width: 100, height: 100))
        let over = CaptureWindow(id: 21, pid: 300, layer: 0, frame: CGRect(x: 399, y: 250, width: 100, height: 100))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [beside, target], current: [over, target], target: 10, points: [point]), .covered(by: 21, point: point))
    }

    func testACaptureIdOnlyCoversTheWindowAndRegionItShowed() {
        let other = CaptureWindow(id: 30, pid: 100, layer: 0, frame: CGRect(x: 1000, y: 100, width: 400, height: 400))
        let record = CaptureRecord(namespace: "a", createdAt: Date(), windows: [target, other], subjectWindow: 10, region: target.frame)
        XCTAssertEqual(CaptureCoverCheck.check(record: record, current: [target, other], target: 10, points: [point]), .unchanged)
        XCTAssertEqual(CaptureCoverCheck.check(record: record, current: [target, other], target: 30, points: [CGPoint(x: 1100, y: 200)]), .otherWindow(10))
        let zoomed = CaptureRecord(namespace: "a", createdAt: Date(), windows: [target], subjectWindow: 10, region: CGRect(x: 380, y: 280, width: 40, height: 40))
        XCTAssertEqual(CaptureCoverCheck.check(record: zoomed, current: [target], target: 10, points: [point]), .unchanged)
        let outside = CGPoint(x: 150, y: 150)
        XCTAssertEqual(CaptureCoverCheck.check(record: zoomed, current: [target], target: 10, points: [outside]), .outsideCapture(point: outside))
    }

    func testHugeCoordinatesAreReportedWithoutTrapping() {
        let far = CGPoint(x: 1e300, y: -1e300)
        let record = CaptureRecord(namespace: "a", createdAt: Date(), windows: [target], subjectWindow: 10, region: target.frame)
        let outcome = CaptureCoverCheck.check(record: record, current: [target], target: 10, points: [far])
        XCTAssertEqual(outcome, .outsideCapture(point: far))
        XCTAssertTrue(outcome.message.contains("lies outside"))
        XCTAssertTrue(CaptureCoverCheck.Outcome.covered(by: 1, point: far).message.contains("now covers"))
    }

    func testACaptureIdNeedsTheStackToShowTheWindowWhereItWasPhotographed() {
        XCTAssertTrue(CaptureCoverCheck.stack([target], shows: 10, at: target.frame))
        XCTAssertFalse(CaptureCoverCheck.stack([target], shows: 10, at: target.frame.insetBy(dx: 0, dy: -20)))
        XCTAssertFalse(CaptureCoverCheck.stack([target], shows: 11, at: target.frame))
        XCTAssertFalse(CaptureCoverCheck.stack(nil, shows: 10, at: target.frame))
    }

    func testEveryPointIsChecked() {
        let dialog = CaptureWindow(id: 13, pid: 300, layer: 0, frame: CGRect(x: 600, y: 500, width: 100, height: 100))
        let end = CGPoint(x: 650, y: 550)
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [dialog, target], target: 10, points: [point, end]),
            .covered(by: 13, point: end)
        )
    }

    /// The check reads the real stacking order, not the filtered screenshot: a password manager left out of the
    /// image still counts when it appears over the point.
    func testAnExcludedAppsWindowOverThePointIsStale() {
        let policy = DisclosurePolicy(ownPid: 999, ownBundleId: nil)
        XCTAssertTrue(policy.excludes(.init(pid: 400, bundleId: "com.1password.1password")))
        let vault = CaptureWindow(id: 40, pid: 400, layer: 0, frame: CGRect(x: 350, y: 250, width: 300, height: 300))
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [vault, target], target: 10, points: [point], ignoringPid: 999),
            .covered(by: 40, point: point)
        )
        // Over a drag's destination (checked before mouse-down with both endpoints, and again before the last move).
        let start = CGPoint(x: 150, y: 150)
        let destination = CGPoint(x: 600, y: 500)
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [vault, target], target: 10, points: [start, destination], ignoringPid: 999),
            .covered(by: 40, point: destination)
        )
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [vault, target], target: 10, points: [destination], ignoringPid: 999, ignoringLayers: [500]),
            .covered(by: 40, point: destination)
        )
    }

    func testOwnOverlayInvisibleWindowsAndIgnoredLayersDoNotCover() {
        let overlay = CaptureWindow(id: 14, pid: 999, layer: 25, frame: CGRect(x: 0, y: 0, width: 2000, height: 2000))
        let clear = CaptureWindow(id: 15, pid: 300, layer: 0, frame: target.frame, alpha: 0)
        let dragImage = CaptureWindow(id: 16, pid: 100, layer: 500, frame: CGRect(x: 380, y: 280, width: 40, height: 40))
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [overlay, clear, dragImage, target], target: 10, points: [point],
                                    ignoringPid: 999, ignoringLayers: [500]),
            .unchanged
        )
        XCTAssertEqual(
            CaptureCoverCheck.check(captured: [target], current: [dragImage, target], target: 10, points: [point]),
            .covered(by: 16, point: point)
        )
    }
}

final class CaptureDragTests: XCTestCase {
    private let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 1, windowID: 2)

    private func drag(continuing: Bool) throws -> (DragFinish, [String]) {
        var posted: [String] = []
        let finish = try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["d1", "d2", "d3"], up: "up@end",
            target: target, currentObservation: { .focused(self.target) },
            post: { posted.append($0) }, pause: { _ in },
            stopUp: "up@d2", stillCurrent: { $0 != .beforeLastMove || continuing }
        )
        return (finish, posted)
    }

    func testDragReachesTheDestinationWhenItStillMatches() throws {
        let (finish, posted) = try drag(continuing: true)
        XCTAssertEqual(finish, .atDestination)
        XCTAssertEqual(posted, ["move", "down", "d1", "d2", "d3", "up@end"])
    }

    func testDragStopsWhereThePointerIsAndNeverMovesBack() throws {
        let (finish, posted) = try drag(continuing: false)
        XCTAssertEqual(finish, .stoppedShort)
        XCTAssertEqual(posted, ["move", "down", "d1", "d2", "up@d2"])
    }

    // The screen as a test scenario sees it: a target window, and a sheet that can appear over it.
    private let window = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 500, height: 500))
    private let sheet = CaptureWindow(id: 11, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 500, height: 500))
    private let dropSheet = CaptureWindow(id: 12, pid: 300, layer: 0, frame: CGRect(x: 300, y: 300, width: 100, height: 100))
    private let start = CGPoint(x: 50, y: 50)
    private let end = CGPoint(x: 350, y: 350)

    /// What main.swift's drag closure decides: both ends before the press, the destination afterwards.
    private func stillCurrent(_ stack: @escaping () -> [CaptureWindow]) -> (PointerCheckpoint) -> Bool {
        let captured = [window]
        let (start, end) = (start, end)
        return { checkpoint in
            let points = checkpoint == .beforePress ? [start, end] : [end]
            return CaptureCoverCheck.check(captured: captured, current: stack(), target: 10, points: points) == .unchanged
        }
    }

    func testABackgroundDragPressesNothingWhenFocusPreparationOpensASheet() {
        var stack = [window]
        var posted: [DragSequence.Step] = []
        // Stands in for withKeyWindow: its focus records open a sheet before the body runs.
        func keyWindowScope(_ body: () -> Void) {
            stack = [sheet, window]
            body()
        }
        var finish: DragFinish?
        keyWindowScope {
            finish = DragSequence.run(
                from: start, to: end, pressPauseMicroseconds: 0,
                stillCurrent: stillCurrent { stack },
                make: { $0 }, post: { posted.append($0) }, pause: { _ in }
            )
        }
        XCTAssertEqual(finish, .notStarted)
        XCTAssertEqual(posted, [])
    }

    func testABackgroundWebKitClickPressesNothingWhenFocusPreparationOpensASheet() {
        var stack = [window]
        var presses: [Int64] = []
        let point = start
        let check = { CaptureCoverCheck.check(captured: [self.window], current: stack, target: 10, points: [point]) == .unchanged }
        stack = [sheet, window] // the key-window scope's focus change
        let pressed = BackgroundInputTransport.gatedPresses(clickCount: 2, stillCurrent: check, make: { ($0, $0) }) { down, _ in presses.append(down) }
        XCTAssertEqual(pressed, 0)
        XCTAssertEqual(presses, [])
        stack = [window]
        XCTAssertEqual(BackgroundInputTransport.gatedPresses(clickCount: 2, stillCurrent: check, make: { ($0, $0) }) { down, _ in presses.append(down) }, 2)
        XCTAssertEqual(presses, [1, 2])
    }

    func testADoubleClickStopsWhenItsFirstPressOpensASheet() {
        var stack = [window]
        var presses: [Int64] = []
        let point = start
        let check = { CaptureCoverCheck.check(captured: [self.window], current: stack, target: 10, points: [point]) == .unchanged }
        let pressed = BackgroundInputTransport.gatedPresses(clickCount: 2, stillCurrent: check, make: { ($0, $0) }) { down, _ in
            presses.append(down)
            stack = [self.sheet, self.window]
        }
        XCTAssertEqual(pressed, 1)
        XCTAssertEqual(presses, [1])
    }

    private struct ReleaseNotMade: Error {}

    func testABackgroundClickWhoseReleaseCannotBeMadePostsNothing() {
        var posted: [String] = []
        XCTAssertThrowsError(try BackgroundInputTransport.gatedPresses(
            clickCount: 2, stillCurrent: { true },
            make: { state -> (down: String, up: String) in
                if state == 2 { throw ReleaseNotMade() } // the second press's release fails to allocate
                return ("down\(state)", "up\(state)")
            },
            post: { down, up in posted += [down, up] }
        ))
        XCTAssertEqual(posted, [], "all presses are made first, so no press is left without its release")
    }

    func testAForegroundClickChecksTheCaptureAfterTheMoveBeforeEachPress() {
        var posted: [String] = []
        var current = true
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 2, target: target, currentObservation: { .focused(self.target) },
            makeEvent: { step in "\(step)" },
            post: { event in
                posted.append(event)
                if event.hasPrefix("buttonUp") { current = false }
            },
            pause: { _ in }, stillCurrent: { current }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 1))
        }
        XCTAssertEqual(posted, ["move", "buttonDown(pressIndex: 1)", "buttonUp(pressIndex: 1)"])
    }

    func testAPressThatOpensASheetReportsTheStaleCaptureNotTheFocusChange() {
        var current = true
        var observation = SyntheticMouseClickDelivery.RecipientObservation.focused(target)
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 2, target: target, currentObservation: { observation },
            makeEvent: { step in "\(step)" },
            post: { event in
                // The first press opens a sheet: it takes focus and covers the point.
                if event.hasPrefix("buttonUp") {
                    observation = .focused(.init(ownerPID: 1, windowID: 99))
                    current = false
                }
            },
            pause: { _ in }, stillCurrent: { current }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 1))
        }
    }

    func testAForegroundScrollSendsNoWheelWhenTheWindowMovedDuringTheMove() {
        var posted: [String] = []
        var current = true
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverScroll(
            move: "move", wheel: "wheel", target: target, currentObservation: { .focused(self.target) },
            post: { event in
                posted.append(event)
                if event == "move" { current = false } // the window moves while the pointer does
            },
            pause: { _ in }, stillCurrent: { current }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 0))
        }
        XCTAssertEqual(posted, ["move"])
    }

    func testABackgroundDragReleasesInPlaceWhenTheFinalMoveOpensADropSheet() {
        var stack = [window]
        var posted: [DragSequence.Step] = []
        let points = DragSequence.points(from: start, to: end)
        let finish = DragSequence.run(
            from: start, to: end, pressPauseMicroseconds: 0,
            stillCurrent: stillCurrent { stack },
            make: { $0 },
            post: { step in
                posted.append(step)
                // The final move itself opens a sheet over the destination.
                if step == .dragged(points[points.count - 1]) { stack = [self.dropSheet, self.window] }
            },
            pause: { _ in }
        )
        XCTAssertEqual(finish, .releasedAfterChange)
        XCTAssertEqual(posted.first, .down(start))
        XCTAssertEqual(posted.last, .up(end), "released where the pointer is, never moved back")
        XCTAssertEqual(posted.count, 1 + points.count + 1)
    }

    func testABackgroundDragThatStillMatchesReachesItsDestination() {
        var posted: [DragSequence.Step] = []
        let finish = DragSequence.run(
            from: start, to: end, pressPauseMicroseconds: 0,
            stillCurrent: stillCurrent { [self.window] },
            make: { $0 }, post: { posted.append($0) }, pause: { _ in }
        )
        XCTAssertEqual(finish, .atDestination)
        XCTAssertEqual(posted.last, .up(end))
    }

    func testAForegroundDragReleasesInPlaceWhenTheFinalMoveOpensADropSheet() throws {
        var stack = [window]
        var posted: [String] = []
        let finish = try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["d1", "d2", "d3"], up: "up@end",
            target: target, currentObservation: { .focused(self.target) },
            post: { event in
                posted.append(event)
                if event == "d3" { stack = [self.dropSheet, self.window] }
            },
            pause: { _ in },
            stopUp: "up@d2", stillCurrent: stillCurrent { stack }
        )
        XCTAssertEqual(finish, .releasedAfterChange)
        XCTAssertEqual(posted, ["move", "down", "d1", "d2", "d3", "up@end"])
    }

    func testAForegroundDragPressesNothingWhenTheStartIsCoveredBeforeThePress() throws {
        var posted: [String] = []
        let finish = try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["d1", "d2"], up: "up@end",
            target: target, currentObservation: { .focused(self.target) },
            post: { posted.append($0) }, pause: { _ in },
            stopUp: "up@d1", stillCurrent: stillCurrent { [self.sheet, self.window] }
        )
        XCTAssertEqual(finish, .notStarted)
        XCTAssertEqual(posted, [], "checked before the global move too")
    }

    func testAForegroundDropOntoAFloatingWindowThatWasAlreadyThereIsRefused() {
        // A palette of another app lay over the destination at capture time too: the cover check accepts it, but a
        // foreground drop would land in it.
        let palette = CaptureWindow(id: 13, pid: 400, layer: 3, frame: CGRect(x: 320, y: 320, width: 80, height: 80))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [palette, window], current: [palette, window], target: 10, points: [end]), .unchanged)
        XCTAssertEqual(CaptureCoverCheck.anyCover(current: [palette, window], target: 10, point: end), 13)
        XCTAssertNil(CaptureCoverCheck.anyCover(current: [palette, window], target: 10, point: start))
        XCTAssertNil(CaptureCoverCheck.anyCover(current: [palette, window], target: 10, point: end, ignoringLayers: [3]))
    }

    func testAPopoverOpenedByThePointerMoveReportsAStaleCapture() {
        let other = SyntheticMouseClickDelivery.RecipientObservation.focused(.init(ownerPID: 1, windowID: 99))
        var observation = SyntheticMouseClickDelivery.RecipientObservation.focused(target)
        var current = true
        let moved = { (event: String) in
            if event == "move" { observation = other; current = false }
        }
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverScroll(
            move: "move", wheel: "wheel", target: target, currentObservation: { observation },
            post: moved, pause: { _ in }, stillCurrent: { current }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 0))
        }
        observation = .focused(target)
        current = true
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["d1"], up: "up", target: target, currentObservation: { observation },
            post: moved, pause: { _ in }, stillCurrent: { _ in current }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 0))
        }
    }

    private struct MakeFailed: Error {}

    func testAnEventThatCannotBeMadeLeavesNoButtonDown() {
        var posted: [DragSequence.Step] = []
        let points = DragSequence.points(from: start, to: end)
        XCTAssertThrowsError(try DragSequence.run(
            from: start, to: end, pressPauseMicroseconds: 0,
            stillCurrent: { _ in true },
            make: { step -> DragSequence.Step in
                // The release (or any move) fails to be made.
                if step == .up(points[points.count - 1]) { throw MakeFailed() }
                return step
            },
            post: { posted.append($0) }, pause: { _ in }
        ))
        XCTAssertEqual(posted, [], "every event is made before the press, so a failure sends nothing")
    }

    func testAPointAtTheEdgeIsRefusedWhenTheWindowMovesWithinTolerance() {
        // The destination is one point inside the right edge; the window then moves left by two points, which the
        // frame tolerance accepts, and the point now lies over the window behind it.
        let behind = CaptureWindow(id: 14, pid: 500, layer: 0, frame: CGRect(x: 0, y: 0, width: 1000, height: 1000))
        let edge = CGPoint(x: 499.5, y: 250)
        let moved = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: -2, y: 0, width: 500, height: 500))
        XCTAssertEqual(CaptureCoverCheck.check(captured: [window, behind], current: [window, behind], target: 10, points: [edge]), .unchanged)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [window, behind], current: [moved, behind], target: 10, points: [edge]), .offTarget(point: edge))
        XCTAssertNil(CaptureCoverCheck.anyCover(current: [moved, behind], target: 10, point: edge), "the cover check alone looks only above the target")
    }

    func testDestinationDecisionFollowsTheCoverCheck() {
        let window = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 500, height: 500))
        let dialog = CaptureWindow(id: 11, pid: 300, layer: 0, frame: CGRect(x: 300, y: 300, width: 100, height: 100))
        let destination = CGPoint(x: 350, y: 350)
        XCTAssertEqual(CaptureCoverCheck.check(captured: [window], current: [window], target: 10, points: [destination]), .unchanged)
        XCTAssertNotEqual(CaptureCoverCheck.check(captured: [window], current: [dialog, window], target: 10, points: [destination]), .unchanged)
    }
}

final class DisclosurePolicyTests: XCTestCase {
    let policy = DisclosurePolicy(ownPid: 50, ownBundleId: "dev.longado.shifu.computer-use")

    func testPasswordManagersAndTheHelperItselfAreLeftOut() {
        XCTAssertTrue(policy.excludes(.init(pid: 1, bundleId: "com.1password.1password")))
        XCTAssertTrue(policy.excludes(.init(pid: 1, bundleId: "com.lastpass.LastPass")))
        XCTAssertTrue(policy.excludes(.init(pid: 2, bundleId: "DEV.longado.shifu.computer-use")))
        XCTAssertTrue(policy.excludes(.init(pid: 50, bundleId: nil)))
        XCTAssertFalse(policy.excludes(.init(pid: 3, bundleId: "com.apple.TextEdit")))
        XCTAssertFalse(policy.excludes(.init(pid: 4, bundleId: nil)))
        XCTAssertTrue(DisclosurePolicy.isBlocked(bundleId: "com.bitwarden.desktop"))
    }

    func testTheCaptureIncludesOnlyClearedWindowsOfTheEnumeration() {
        let vault = DisclosurePolicy.AppRef(pid: 1, bundleId: "com.1password.1password")
        let editor = DisclosurePolicy.AppRef(pid: 3, bundleId: "com.apple.TextEdit")
        let helper = DisclosurePolicy.AppRef(pid: 50, bundleId: "dev.longado.shifu.computer-use")
        let enumerated: [DisclosurePolicy.WindowRef] = [
            .init(id: 10, owner: editor), .init(id: 11, owner: vault), .init(id: 12, owner: helper), .init(id: 13, owner: nil),
        ]
        let shown = policy.shownWindows(engineWindows: enumerated)
        XCTAssertEqual(shown, [10])
        // A blocked app's window that opens after enumeration is in no include list, so it cannot be captured.
        let late = DisclosurePolicy.WindowRef(id: 99, owner: vault)
        XCTAssertFalse(shown.contains(late.id))
        XCTAssertFalse(policy.shownWindows(engineWindows: enumerated + [late]).contains(99))
    }

    func testAnAllowedSetNamesOnlyThoseAppsAndNeverABlockedOne() {
        let windows: [DisclosurePolicy.WindowRef] = [
            .init(id: 1, owner: .init(pid: 1, bundleId: "com.1password.1password")), .init(id: 2, owner: .init(pid: 3, bundleId: "com.apple.TextEdit")),
            .init(id: 3, owner: .init(pid: 4, bundleId: "com.apple.Notes")),
        ]
        XCTAssertEqual(policy.shownWindows(scope: .only(pids: [1, 3, 9]), engineWindows: windows), [2])
    }
}

final class ScreenshotGeometryTests: XCTestCase {
    func testElementFramesBecomeScreenshotPixelsRoundedOutwardAndClipped() {
        XCTAssertEqual(ScreenshotGeometry.pixelFrame(CGRect(x: 10, y: 20, width: 30, height: 40), scaleX: 2, scaleY: 2, imageWidth: 1000, imageHeight: 1000), [20, 40, 60, 80])
        XCTAssertEqual(ScreenshotGeometry.pixelFrame(CGRect(x: 10.3, y: 0, width: 10, height: 10), scaleX: 0.5, scaleY: 0.5, imageWidth: 100, imageHeight: 100), [5, 0, 6, 5])
        XCTAssertEqual(ScreenshotGeometry.pixelFrame(CGRect(x: -10, y: 90, width: 30, height: 30), scaleX: 1, scaleY: 1, imageWidth: 100, imageHeight: 100), [0, 90, 20, 10])
        XCTAssertNil(ScreenshotGeometry.pixelFrame(CGRect(x: 200, y: 0, width: 10, height: 10), scaleX: 1, scaleY: 1, imageWidth: 100, imageHeight: 100))
        XCTAssertNil(ScreenshotGeometry.pixelFrame(CGRect(x: 0, y: 0, width: 0, height: 10), scaleX: 1, scaleY: 1, imageWidth: 100, imageHeight: 100))
        // An empty frame at a fractional position must not round into a visible box.
        XCTAssertNil(ScreenshotGeometry.pixelFrame(CGRect(x: 10.25, y: 0, width: 0, height: 4), scaleX: 1, scaleY: 1, imageWidth: 100, imageHeight: 100))
    }

    func testZoomCropsAtNativeResolutionInsideTheWindow() {
        let crop = ScreenshotGeometry.zoomCrop(region: CGRect(x: 100, y: 50, width: 200, height: 100), windowSize: CGSize(width: 800, height: 600), imageWidth: 1600, imageHeight: 1200)
        XCTAssertEqual(crop?.pixels, CGRect(x: 200, y: 100, width: 400, height: 200))
        XCTAssertEqual(crop?.points, CGRect(x: 100, y: 50, width: 200, height: 100))
        // Fractional regions report the region the rounded pixels really cover.
        let fractional = ScreenshotGeometry.zoomCrop(region: CGRect(x: 0.75, y: 0, width: 1, height: 1), windowSize: CGSize(width: 800, height: 600), imageWidth: 800, imageHeight: 600)
        XCTAssertEqual(fractional?.pixels, CGRect(x: 0, y: 0, width: 2, height: 1))
        XCTAssertEqual(fractional?.points, CGRect(x: 0, y: 0, width: 2, height: 1))
        let clipped = ScreenshotGeometry.zoomCrop(region: CGRect(x: 700, y: 500, width: 300, height: 300), windowSize: CGSize(width: 800, height: 600), imageWidth: 1600, imageHeight: 1200)
        XCTAssertEqual(clipped?.points, CGRect(x: 700, y: 500, width: 100, height: 100))
        XCTAssertEqual(clipped?.pixels, CGRect(x: 1400, y: 1000, width: 200, height: 200))
        XCTAssertNil(ScreenshotGeometry.zoomCrop(region: CGRect(x: 900, y: 0, width: 10, height: 10), windowSize: CGSize(width: 800, height: 600), imageWidth: 1600, imageHeight: 1200))
        XCTAssertNil(ScreenshotGeometry.zoomCrop(region: CGRect(x: 0, y: 0, width: 0, height: 10), windowSize: CGSize(width: 800, height: 600), imageWidth: 1600, imageHeight: 1200))
    }

    func testANegativeZoomSizeIsRefusedNotMirrored() {
        XCTAssertNil(ScreenshotGeometry.zoomCrop(region: CGRect(x: 50, y: 50, width: -20, height: 10), windowSize: CGSize(width: 800, height: 600), imageWidth: 800, imageHeight: 600))
        XCTAssertNil(ScreenshotGeometry.zoomCrop(region: CGRect(x: 50, y: 50, width: 20, height: -10), windowSize: CGSize(width: 800, height: 600), imageWidth: 800, imageHeight: 600))
    }

    func testWindowsBelongToTheDisplayHoldingMostOfThem() {
        let displays = [CGRect(x: 0, y: 0, width: 1440, height: 900), CGRect(x: 1440, y: 0, width: 1920, height: 1080)]
        XCTAssertEqual(ScreenshotGeometry.displayIndex(for: CGRect(x: 100, y: 100, width: 400, height: 300), displays: displays), 0)
        XCTAssertEqual(ScreenshotGeometry.displayIndex(for: CGRect(x: 1300, y: 100, width: 400, height: 300), displays: displays), 1)
        XCTAssertNil(ScreenshotGeometry.displayIndex(for: CGRect(x: -900, y: 0, width: 400, height: 300), displays: displays))
    }
}

final class DisplayCaptureSwitchTests: XCTestCase {
    func testDisplayScreenshotsNeedTheGrantsScope() {
        let scope = GrantScope(bundleIds: ["com.apple.TextEdit"])
        XCTAssertEqual(DisplayCaptureSwitch.decide(scope: nil, noScreenshot: false), .needsGrants)
        XCTAssertEqual(DisplayCaptureSwitch.decide(scope: nil, noScreenshot: true), .skipped)
        XCTAssertEqual(DisplayCaptureSwitch.decide(scope: scope, noScreenshot: false), .capture(scope))
        XCTAssertEqual(DisplayCaptureSwitch.decide(scope: scope, noScreenshot: true), .skipped)
    }
}

final class GrantScopeTests: XCTestCase {
    let policy = DisclosurePolicy(ownPid: 50, ownBundleId: "dev.longado.shifu.computer-use")

    struct Found: Error {}

    func testResolvingNeverTellsAnUngrantedAppFromAMissingOne() {
        let scope = GrantScope(bundleIds: ["com.apple.TextEdit"])
        let id: (String) -> String? = { $0 }
        func outcome(_ query: String, _ resolve: () throws -> String) -> String {
            switch scope.resolve(query, bundleId: id, using: resolve) {
            case .app(let app): return "app \(app)"
            case .outside: return "outside"
            case .failed: return "failed"
            }
        }
        XCTAssertEqual(outcome("TextEdit") { "com.apple.textedit" }, "app com.apple.textedit")
        // A pid or name that resolves to an ungranted app, and one that resolves to nothing or a blocked app: the same.
        XCTAssertEqual(outcome("pid:812") { "com.apple.mail" }, "outside")
        XCTAssertEqual(outcome("pid:813") { throw Found() }, "outside")
        XCTAssertEqual(outcome("1Password") { throw Found() }, "outside")
        // A granted bundle ID that is not running keeps its own error.
        XCTAssertEqual(outcome(" com.apple.TextEdit ") { throw Found() }, "failed")
    }

    func testOnlyTheGrantedAppsRunningInstancesAreCaptured() {
        let scope = GrantScope(bundleIds: ["com.apple.TextEdit", "com.apple.finder"])
        let editor = DisclosurePolicy.AppRef(pid: 3, bundleId: "com.apple.textedit")
        let secondEditor = DisclosurePolicy.AppRef(pid: 4, bundleId: "com.apple.TextEdit")
        let mail = DisclosurePolicy.AppRef(pid: 5, bundleId: "com.apple.mail")
        let anonymous = DisclosurePolicy.AppRef(pid: 6, bundleId: nil)
        let helper = DisclosurePolicy.AppRef(pid: 50, bundleId: "dev.longado.shifu.computer-use")
        let windows: [DisclosurePolicy.WindowRef] = [
            .init(id: 1, owner: editor), .init(id: 2, owner: mail), .init(id: 3, owner: secondEditor),
            .init(id: 4, owner: anonymous), .init(id: 5, owner: nil), .init(id: 6, owner: helper),
        ]
        let captureScope = scope.captureScope(engineWindows: windows)
        XCTAssertEqual(captureScope, .only(pids: [3, 4]))
        XCTAssertEqual(policy.shownWindows(scope: captureScope, engineWindows: windows), [1, 3])
        // A granted app's window that opens after the filter is built is not in it either.
        let late = DisclosurePolicy.WindowRef(id: 9, owner: DisclosurePolicy.AppRef(pid: 7, bundleId: "com.apple.TextEdit"))
        XCTAssertFalse(policy.shownWindows(scope: captureScope, engineWindows: windows + [late]).contains(9))
    }

    func testABlockedAppStaysOutEvenWhenGranted() {
        let vault = DisclosurePolicy.AppRef(pid: 1, bundleId: "com.1password.1password")
        let scope = GrantScope(bundleIds: ["com.1password.1password"])
        let windows = [DisclosurePolicy.WindowRef(id: 1, owner: vault)]
        XCTAssertEqual(policy.shownWindows(scope: scope.captureScope(engineWindows: windows), engineWindows: windows), [])
    }

    func testAnAppWithoutABundleIdIsNeverInAGrant() {
        let scope = GrantScope(bundleIds: ["com.apple.TextEdit"])
        XCTAssertTrue(scope.contains(bundleId: "COM.APPLE.TEXTEDIT"))
        XCTAssertFalse(scope.contains(bundleId: nil))
        XCTAssertFalse(scope.contains(bundleId: "com.apple.TextEdit.helper"))
        XCTAssertEqual(GrantScope(bundleIds: []).captureScope(engineWindows: []), .only(pids: []))
    }
}

final class ForegroundRestoreArmingTests: XCTestCase {
    /// The person's desktop as the restore code would see and change it.
    private final class Desk {
        var frontApp = "Mail"
        var activations: [String] = []
        var pointerWarps = 0
    }

    private func restore(_ desk: Desk, to app: String) -> String {
        desk.activations.append(app)
        desk.pointerWarps += 1
        return "restored"
    }

    private struct NotFocused: Error {}
    private let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 1, windowID: 2)
    private let other = SyntheticMouseClickDelivery.Recipient(ownerPID: 9, windowID: 9)

    func testARequestRefusedBeforeAnySideEffectTouchesNothing() {
        let desk = Desk()
        let arming = ForegroundRestoreArming { desk.frontApp }
        // The person switches apps while the capture precheck runs; the precheck then refuses the action.
        desk.frontApp = "Notes"
        XCTAssertNil(arming.finish { self.restore(desk, to: $0) })
        XCTAssertEqual(desk.activations, [])
        XCTAssertEqual(desk.pointerWarps, 0)
    }

    func testAFocusSwitchDuringStateCaptureSendsNoKeys() {
        let desk = Desk()
        desk.frontApp = "TextEdit" // the target already has focus
        let arming = ForegroundRestoreArming { () -> String in
            let state = desk.frontApp
            desk.frontApp = "Messages" // the person switches apps while the state is read
            return state
        }
        var keys: [String] = []
        XCTAssertThrowsError(try ForegroundDispatch.run(
            prepare: arming.prepare,
            check: { guard desk.frontApp == "TextEdit" else { throw NotFocused() } },
            arm: arming.arm,
            act: { keys += ["a", "b"] }
        ))
        XCTAssertEqual(keys, [], "the focus check runs after the state read, so no key reaches Messages")
        XCTAssertNil(arming.finish { self.restore(desk, to: $0) })
        XCTAssertEqual(desk.activations, [])
    }

    func testARejectedFirstRecipientCheckInScrollOrDragNeitherActivatesNorWarps() {
        for path in ["scroll", "drag"] {
            let desk = Desk()
            let arming = ForegroundRestoreArming { desk.frontApp }
            arming.prepare()
            var posted: [String] = []
            let post: (String) -> Void = { arming.arm(); posted.append($0) }
            XCTAssertThrowsError(try {
                if path == "scroll" {
                    try SyntheticMouseClickDelivery.deliverScroll(
                        move: "move", wheel: "wheel", target: target, currentObservation: { .focused(self.other) },
                        post: post, pause: { _ in }
                    )
                } else {
                    try SyntheticMouseClickDelivery.deliverDrag(
                        move: "move", down: "down", dragged: ["d1"], up: "up", target: target,
                        currentObservation: { .focused(self.other) }, post: post, pause: { _ in }
                    )
                }
            }(), path)
            XCTAssertEqual(posted, [], path)
            XCTAssertNil(arming.finish { self.restore(desk, to: $0) }, path)
            XCTAssertEqual(desk.activations, [], path)
            XCTAssertEqual(desk.pointerWarps, 0, path)
        }
    }

    func testAnAlreadyFocusedElementWhoseActionOpensAnotherAppOwesRestoration() {
        let desk = Desk()
        desk.frontApp = "TextEdit" // the target is already frontmost: no activation happens
        let arming = ForegroundRestoreArming { desk.frontApp }
        // AXPress on a link: the action itself brings the browser forward.
        ForegroundDispatch.run(prepare: arming.prepare, check: {}, arm: arming.arm, act: { desk.frontApp = "Safari" })
        XCTAssertEqual(arming.finish { self.restore(desk, to: $0) }, "restored", "restoration is owed and reported")
        XCTAssertEqual(desk.activations, ["TextEdit"])
    }

    func testAForegroundClickWithAnInitialMismatchSendsNothingAndArmsNothing() {
        for (observation, current) in [(SyntheticMouseClickDelivery.RecipientObservation.focused(other), true), (.focused(target), false)] {
            let desk = Desk()
            let arming = ForegroundRestoreArming { desk.frontApp }
            arming.prepare()
            var posted: [String] = []
            XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
                clickCount: 1, target: target, currentObservation: { observation },
                makeEvent: { "\($0)" }, post: { arming.arm(); posted.append($0) }, pause: { _ in },
                stillCurrent: { current }
            ))
            XCTAssertEqual(posted, [], "not even the global pointer move")
            XCTAssertFalse(arming.isArmed)
            XCTAssertNil(arming.finish { self.restore(desk, to: $0) })
        }
    }

    private struct EventNotMade: Error {}

    func testAForegroundMultiClickThatCannotMakeAnEventSendsNothing() {
        var posted: [String] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 2, target: target, currentObservation: { .focused(self.target) },
            makeEvent: { step -> String in
                if step == .buttonUp(pressIndex: 2) { throw EventNotMade() }
                return "\(step)"
            },
            post: { posted.append($0) }, pause: { _ in }
        ))
        XCTAssertEqual(posted, [], "every pair is made before the first press")
    }

    func testAForegroundScrollOrDragWithAMatchingRecipientAndAStaleCaptureSendsNothing() throws {
        var posted: [String] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverScroll(
            move: "move", wheel: "wheel", target: target, currentObservation: { .focused(self.target) },
            post: { posted.append($0) }, pause: { _ in }, stillCurrent: { false }
        )) { error in
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure, .captureChanged(deliveredPresses: 0))
        }
        // A window already over the drop point: the start's recipient is fine, the capture check is not.
        let finish = try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["d1", "d2"], up: "up", target: target,
            currentObservation: { .focused(self.target) }, post: { posted.append($0) }, pause: { _ in },
            stopUp: "up@d1", stillCurrent: { _ in false }
        )
        XCTAssertEqual(finish, .notStarted)
        XCTAssertEqual(posted, [], "not even the global pointer move")
    }

    func testTheStateIsTheLatestPreparedBeforeArmingAndFixedAfter() {
        let desk = Desk()
        let arming = ForegroundRestoreArming { desk.frontApp }
        arming.prepare()
        desk.frontApp = "Notes"
        arming.prepare() // just before the last recipient check
        arming.arm()
        desk.frontApp = "TextEdit"
        arming.prepare() // later side effects do not re-record
        arming.arm()
        XCTAssertEqual(arming.finish { self.restore(desk, to: $0) }, "restored")
        XCTAssertEqual(desk.activations, ["Notes"])
    }
}

final class ForegroundPixelFallbackTests: XCTestCase {
    func testAForegroundElementWithoutAnActionIsRefusedEvenIfAWindowCameForwardDuringInventory() {
        // --restore-window on an element index without AXPress: a window came over the element while the app's
        // inventory was read, and the raise then hid it from every later stack read. The pixel fallback is refused
        // outright, so neither a press nor a wheel event is sent.
        var presses = 0
        var wheels = 0
        for action in ["click", "scroll"] {
            switch ElementDispatchRoute.route(accessibilityAction: false, foreground: true) {
            case .pixels: if action == "click" { presses += 1 } else { wheels += 1 }
            case .accessibility, .refused: break
            }
        }
        XCTAssertEqual(ElementDispatchRoute.route(accessibilityAction: false, foreground: true), .refused)
        XCTAssertEqual(presses, 0)
        XCTAssertEqual(wheels, 0)
    }

    func testAccessibilityActionsAndBackgroundFallbacksAreUnchanged() {
        XCTAssertEqual(ElementDispatchRoute.route(accessibilityAction: true, foreground: true), .accessibility)
        XCTAssertEqual(ElementDispatchRoute.route(accessibilityAction: true, foreground: false), .accessibility)
        XCTAssertEqual(ElementDispatchRoute.route(accessibilityAction: false, foreground: false), .pixels)
    }
}

final class CaptureDeadlineTests: XCTestCase {
    private let window = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 500, height: 500))

    func testAnIdRedeemedJustBeforeExpiryCannotAuthorizeInputAfterIt() throws {
        let takenAt = Date(timeIntervalSince1970: 1_000)
        let record = CaptureRecord(namespace: "s", createdAt: takenAt, windows: [window], subjectWindow: 10, region: window.frame,
                                   expiresAt: takenAt.addingTimeInterval(CaptureStore.lifetime))
        var store = CaptureStore()
        store.register(record, id: "cap_1")
        var now = takenAt.addingTimeInterval(59)
        let redeemed = try store.redeem("cap_1", namespace: "s", now: now).get()
        let point = CGPoint(x: 50, y: 50)
        XCTAssertEqual(CaptureCoverCheck.check(record: redeemed, current: [window], target: 10, points: [point], now: now), .unchanged)
        now = takenAt.addingTimeInterval(61) // a slow tree walk
        var presses: [Int64] = []
        let pressed = BackgroundInputTransport.gatedPresses(
            clickCount: 1,
            stillCurrent: { CaptureCoverCheck.check(record: redeemed, current: [self.window], target: 10, points: [point], now: now) == .unchanged },
            make: { ($0, $0) }, post: { down, _ in presses.append(down) }
        )
        XCTAssertEqual(CaptureCoverCheck.check(record: redeemed, current: [window], target: 10, points: [point], now: now), .expired)
        XCTAssertTrue(CaptureCoverCheck.Outcome.expired.message.contains("expired"))
        XCTAssertEqual(pressed, 0)
        XCTAssertEqual(presses, [])
    }

    func testAnElementBaselineHasNoDeadline() {
        let baseline = CaptureRecord(namespace: "s", createdAt: Date(timeIntervalSince1970: 0), windows: [window], subjectWindow: 10)
        XCTAssertEqual(CaptureCoverCheck.check(record: baseline, current: [window], target: 10, points: [CGPoint(x: 5, y: 5)]), .unchanged)
    }

    func testATargetClosedBetweenReadsIsAStaleCapture() {
        for code in ["app_not_found", "window_not_found", "window_stale"] {
            XCTAssertTrue(CaptureTargetLoss.isClosedTarget(code: code), code)
        }
        XCTAssertFalse(CaptureTargetLoss.isClosedTarget(code: "permission_denied"))
    }
}

final class ForegroundElementPrecheckTests: XCTestCase {
    /// The foreground flow in miniature: decided first, raised only when the decision is to go on.
    private func dispatch(offersAction: Bool?, accessibilityPossible: Bool, raise: () -> Void) -> ForegroundElementPrecheck.Decision {
        let decision = ForegroundElementPrecheck.decide(offersAction: offersAction, accessibilityPossible: accessibilityPossible)
        if decision == .proceed { raise() }
        return decision
    }

    func testAnUnknownIndexUnderRestoreWindowRaisesNothing() {
        // click and scroll with --restore-window and an index this caller's read does not hold (never read, pruned
        // or expired): refused as element_not_found before any activation or raise.
        var activations = 0
        for accessibilityPossible in [true, false] { // click: AXPress possible; scroll: fractional pages are not
            XCTAssertEqual(dispatch(offersAction: nil, accessibilityPossible: accessibilityPossible) { activations += 1 }, .elementNotFound)
        }
        XCTAssertEqual(activations, 0)
    }

    func testAKnownIndexProceedsOrNeedsBackground() {
        var activations = 0
        XCTAssertEqual(dispatch(offersAction: true, accessibilityPossible: true) { activations += 1 }, .proceed)
        XCTAssertEqual(dispatch(offersAction: false, accessibilityPossible: true) { activations += 1 }, .needsBackground)
        XCTAssertEqual(dispatch(offersAction: true, accessibilityPossible: false) { activations += 1 }, .needsBackground)
        XCTAssertEqual(activations, 1)
    }
}

final class SingleRecoveryTests: XCTestCase {
    func testWindowSelectionAfterTheFirstRaiseCannotRaiseAgain() {
        // observe raises the target; AX then briefly offers no focused or usable window while WindowServer still
        // lists one. The person has meanwhile picked another app; a second raise would cover it.
        let request = ForegroundRestoreArming { "person's app" }
        var activations = 0
        func recoverWindow() {
            guard request.claimRecovery() else { return }
            request.prepare()
            request.arm()
            activations += 1
        }
        recoverWindow() // observe, at the start
        let axHasWindow = false
        if !axHasWindow { recoverWindow() } // what the focused-window lookup used to do
        XCTAssertEqual(activations, 1)
        XCTAssertTrue(request.isArmed)

        // The next request starts with its own allowance.
        let next = ForegroundRestoreArming { "person's app" }
        XCTAssertTrue(next.claimRecovery())
        XCTAssertFalse(next.claimRecovery())
    }
}

final class DeliveredBaselineTests: XCTestCase {
    private let window = CaptureWindow(id: 10, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 500, height: 500))
    private let sheet = CaptureWindow(id: 11, pid: 100, layer: 0, frame: CGRect(x: 0, y: 0, width: 300, height: 200))
    private let key = "s|10"

    func testAFailedWaitLeavesNoBaselineSoTheElementIsNotPressed() {
        var baselines = DeliveredBaselines()
        let t0 = Date(timeIntervalSince1970: 1_000)
        baselines.record(key: key, pid: 100, stack: [window], mayDiscard: false, now: t0) // get-app-state, returned
        // get-app-state --wait-for: the first poll sees a new sheet over the element; a later poll fails, so the
        // caller receives only an error and never sees the sheet.
        baselines.record(key: key, pid: 100, stack: [sheet, window], mayDiscard: true, now: t0.addingTimeInterval(1))

        // Had that poll become the baseline, the sheet would pass as a cover the caller already knew about.
        let unseen = CaptureRecord(namespace: "s", createdAt: t0, windows: [sheet, window], subjectWindow: 10, region: window.frame)
        XCTAssertEqual(CaptureCoverCheck.check(record: unseen, current: [sheet, window], target: 10, points: [CGPoint(x: 50, y: 50)]), .unchanged)

        // An element index dispatched by pixels: no baseline, so it is refused (stale_capture) and nothing is pressed.
        var presses: [Int64] = []
        if let seen = baselines.baseline(key: key, pid: 100), let stack = seen.stack {
            let record = CaptureRecord(namespace: "s", createdAt: seen.at, windows: stack, subjectWindow: 10, region: window.frame)
            _ = BackgroundInputTransport.gatedPresses(
                clickCount: 1,
                stillCurrent: { CaptureCoverCheck.check(record: record, current: [self.sheet, self.window], target: 10, points: [CGPoint(x: 50, y: 50)]) == .unchanged },
                make: { ($0, $0) }, post: { down, _ in presses.append(down) }
            )
        }
        XCTAssertNil(baselines.baseline(key: key, pid: 100))
        XCTAssertEqual(presses, [])
    }

    func testAReturnedReadIsTheBaseline() {
        var baselines = DeliveredBaselines()
        let now = Date(timeIntervalSince1970: 1_000)
        baselines.record(key: key, pid: 100, stack: [sheet, window], mayDiscard: false, now: now)
        XCTAssertEqual(baselines.baseline(key: key, pid: 100)?.stack, [sheet, window])
        XCTAssertNil(baselines.baseline(key: key, pid: 101), "another process")
        baselines.record(key: key, pid: 100, stack: nil, mayDiscard: false, now: now)
        XCTAssertNil(baselines.baseline(key: key, pid: 100), "no stack to check against")
    }
}

final class SnapshotNamespaceTests: XCTestCase {
    /// Two launches naming the same session (or none) are separate namespaces under their grants; without a grant
    /// (a request no relay checked) the names are as before.
    func testTheGrantSeparatesSameNamedSessions() {
        XCTAssertNotEqual(SnapshotNamespace.of(grant: "aaaa", session: "s", worktree: nil), SnapshotNamespace.of(grant: "bbbb", session: "s", worktree: nil))
        XCTAssertNotEqual(SnapshotNamespace.of(grant: "aaaa", session: nil, worktree: nil), SnapshotNamespace.of(grant: "bbbb", session: nil, worktree: nil))
        XCTAssertNotEqual(SnapshotNamespace.of(grant: "aaaa", session: "s", worktree: nil), SnapshotNamespace.of(grant: "aaaa", session: "t", worktree: nil))
        XCTAssertEqual(SnapshotNamespace.of(grant: nil, session: "s", worktree: nil), "session:s")
        XCTAssertEqual(SnapshotNamespace.of(grant: "", session: nil, worktree: "w"), "worktree:w")
        XCTAssertEqual(SnapshotNamespace.of(grant: nil, session: nil, worktree: nil), "default")
        // A grant's default is explicit: it never falls back to the shared, unnamespaced cache.
        XCTAssertNotEqual(SnapshotNamespace.of(grant: "aaaa", session: nil, worktree: nil), "default")
        // Capture IDs follow the namespace: one launch cannot redeem another's.
        var store = CaptureStore()
        let mine = SnapshotNamespace.of(grant: "aaaa", session: "s", worktree: nil)
        store.register(CaptureRecord(namespace: mine, createdAt: Date(timeIntervalSince1970: 0), windows: [], subjectWindow: 1), id: "cap_1")
        XCTAssertEqual(store.redeem("cap_1", namespace: SnapshotNamespace.of(grant: "bbbb", session: "s", worktree: nil), now: Date(timeIntervalSince1970: 1)), .failure(.unknown))
        XCTAssertNoThrow(try store.redeem("cap_1", namespace: mine, now: Date(timeIntervalSince1970: 1)).get())
    }
}
