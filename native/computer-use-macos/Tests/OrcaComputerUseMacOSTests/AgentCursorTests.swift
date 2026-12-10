import CoreGraphics
import Foundation
import XCTest
@testable import OrcaComputerUseMacOSCore

/// The agent cursor without a window: its setting, where it goes on which display, how it moves, its sparks, and that
/// with the setting off no window is ever made. No test here creates a panel or anything else that reaches the screen.
final class AgentCursorTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("agent-cursor-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private func control(_ text: String) throws -> String {
        let path = folder.appendingPathComponent("control.json").path
        try text.write(toFile: path, atomically: true, encoding: .utf8)
        return path
    }

    // MARK: setting

    func testOnlyAnExplicitTrueTurnsTheCursorOn() throws {
        XCTAssertTrue(AgentCursorSetting.isOn(controlPath: try control(#"{"v":1,"stopped":false,"overlay":true}"#)))
        for text in [#"{"v":1,"stopped":false,"stopGeneration":0}"#, #"{"overlay":false}"#, #"{"overlay":"true"}"#,
                     #"{"overlay":1}"#, #"{"overlay":null}"#, "{\"overlay\":tr", "[true]", ""] {
            XCTAssertFalse(AgentCursorSetting.isOn(controlPath: try control(text)), text)
        }
        XCTAssertFalse(AgentCursorSetting.isOn(controlPath: folder.appendingPathComponent("missing.json").path))
        XCTAssertFalse(AgentCursorSetting.isOn(controlPath: nil))
        XCTAssertFalse(AgentCursorSetting.isOn(Data((#"{"overlay":true,"pad":""#
            + String(repeating: "x", count: 64 * 1024) + #""}"#).utf8)), "larger than the relay reads")
    }

    // MARK: geometry

    func testAPointOnTheMainDisplayFlipsToThePanelsCoordinates() {
        let main = CGRect(x: 0, y: 0, width: 1512, height: 982)
        let placed = AgentCursorGeometry.place(CGPoint(x: 100, y: 50), displays: [main])
        XCTAssertEqual(placed, AgentCursorPlacement(display: 0, panelFrame: main, point: CGPoint(x: 100, y: 932)))
    }

    func testEachDisplayUsesItsOwnFrameWhereverItSits() {
        let main = CGRect(x: 0, y: 0, width: 1512, height: 982)
        // Right of the main display, its top 200 points higher (Quartz y runs down).
        let right = CGRect(x: 1512, y: -200, width: 1920, height: 1080)
        // Above and to the left.
        let above = CGRect(x: -1000, y: -1440, width: 2560, height: 1440)
        let displays = [main, right, above]

        let onRight = AgentCursorGeometry.place(CGPoint(x: 1600, y: -100), displays: displays)
        XCTAssertEqual(onRight?.display, 1)
        // AppKit: bottom of that display is 982 - 880 = 102 above the main display's bottom.
        XCTAssertEqual(onRight?.panelFrame, CGRect(x: 1512, y: 102, width: 1920, height: 1080))
        XCTAssertEqual(onRight?.point, CGPoint(x: 88, y: 980))

        let onAbove = AgentCursorGeometry.place(CGPoint(x: -500, y: -40), displays: displays)
        XCTAssertEqual(onAbove?.display, 2)
        XCTAssertEqual(onAbove?.panelFrame, CGRect(x: -1000, y: 982, width: 2560, height: 1440))
        XCTAssertEqual(onAbove?.point, CGPoint(x: 500, y: 40))

        // The main display is found by its origin, not its place in the list.
        XCTAssertEqual(AgentCursorGeometry.place(CGPoint(x: 1600, y: -100), displays: [right, main])?.panelFrame,
                       CGRect(x: 1512, y: 102, width: 1920, height: 1080))
    }

    func testAPointOnNoDisplayShowsNothing() {
        let main = CGRect(x: 0, y: 0, width: 1512, height: 982)
        XCTAssertNil(AgentCursorGeometry.place(CGPoint(x: 2000, y: 10), displays: [main]))
        XCTAssertNil(AgentCursorGeometry.place(CGPoint(x: CGFloat.nan, y: 10), displays: [main]))
        XCTAssertNil(AgentCursorGeometry.place(CGPoint(x: 10, y: 10), displays: []))
    }

    func testCursorPanelsOfHelperProcessesNeverCoverAnything() {
        let level = 1000
        let windows = [
            CaptureWindow(id: 1, pid: 50, layer: level, frame: CGRect(x: 0, y: 0, width: 1512, height: 982)),  // another relay's cursor
            CaptureWindow(id: 2, pid: 51, layer: level, frame: CGRect(x: 0, y: 0, width: 1512, height: 982)),  // this helper's
            CaptureWindow(id: 3, pid: 50, layer: 3, frame: CGRect(x: 10, y: 10, width: 400, height: 300)),     // a helper's permission window
            CaptureWindow(id: 4, pid: 77, layer: level, frame: CGRect(x: 0, y: 0, width: 1512, height: 982)),  // a screen saver
            CaptureWindow(id: 5, pid: 90, layer: 0, frame: CGRect(x: 100, y: 100, width: 800, height: 600)),
        ]
        let kept = AgentCursorWindows.removingCursorPanels(windows, helperPids: [50, 51], level: level)
        XCTAssertEqual(kept.map(\.id), [3, 4, 5])
    }

    // MARK: motion

    private let main = CGRect(x: 0, y: 0, width: 1512, height: 982)
    private func placement(_ x: CGFloat, _ y: CGFloat, display: Int = 0) -> AgentCursorPlacement {
        AgentCursorPlacement(display: display, panelFrame: display == 0 ? main : CGRect(x: 1512, y: 0, width: 800, height: 600),
                             point: CGPoint(x: x, y: y))
    }

    func testTheRingGlidesFromWhereItWasAndBurstsOnAClick() {
        let now = Date(timeIntervalSince1970: 1000)
        let first = AgentCursorMotion.plan(previous: nil, next: placement(10, 10), now: now, click: true, reduceMotion: false)
        XCTAssertNil(first.from)
        XCTAssertEqual(first.glide, 0)
        XCTAssertTrue(first.burst)

        let second = AgentCursorMotion.plan(previous: (placement(10, 10), now), next: placement(200, 300),
                                            now: now.addingTimeInterval(1), click: false, reduceMotion: false)
        XCTAssertEqual(second.from, CGPoint(x: 10, y: 10))
        XCTAssertGreaterThan(second.glide, 0)
        XCTAssertFalse(second.burst, "only a click bursts")

        let stale = AgentCursorMotion.plan(previous: (placement(10, 10), now), next: placement(200, 300),
                                           now: now.addingTimeInterval(AgentCursorMotion.glideMemory + 1), click: false, reduceMotion: false)
        XCTAssertNil(stale.from, "a point from long ago is not where the cursor was")

        let otherDisplay = AgentCursorMotion.plan(previous: (placement(10, 10), now), next: placement(20, 20, display: 1),
                                                  now: now.addingTimeInterval(1), click: true, reduceMotion: false)
        XCTAssertNil(otherDisplay.from, "no glide across displays")
    }

    func testReduceMotionShowsTheRingWithNoGlideAndNoBurst() {
        let now = Date(timeIntervalSince1970: 1000)
        let plan = AgentCursorMotion.plan(previous: (placement(10, 10), now), next: placement(200, 300),
                                          now: now.addingTimeInterval(0.5), click: true, reduceMotion: true)
        XCTAssertNil(plan.from)
        XCTAssertEqual(plan.glide, 0)
        XCTAssertFalse(plan.burst)
        XCTAssertGreaterThan(plan.hold, 0)
    }

    func testEveryShowingIsGoneWithinASecond() {
        let now = Date(timeIntervalSince1970: 1000)
        for previous in [nil, (placement(10, 10), now)] as [(placement: AgentCursorPlacement, at: Date)?] {
            for (click, reduce) in [(true, false), (false, false), (true, true)] {
                let plan = AgentCursorMotion.plan(previous: previous, next: placement(300, 300), now: now, click: click, reduceMotion: reduce)
                XCTAssertLessThanOrEqual(plan.total, 1.0)
                XCTAssertEqual(plan.total, AgentCursorMotion.longest, accuracy: 1e-9)
            }
        }
    }

    // MARK: sparks

    func testABurstHasEightToFourteenSparksSpreadAllAround() {
        var counts = Set<Int>()
        for seed in UInt64(0)..<300 {
            let sparks = SparkBurst.sparks(seed: seed)
            counts.insert(sparks.count)
            XCTAssertTrue(SparkBurst.counts.contains(sparks.count))
            for spark in sparks {
                XCTAssertTrue(SparkBurst.distances.contains(spark.distance))
                XCTAssertTrue(SparkBurst.radii.contains(spark.radius))
                XCTAssertTrue(SparkBurst.durations.contains(spark.duration))
                XCTAssertTrue(SparkBurst.delays.contains(spark.delay))
                // Each burst ends well before the ring has faded.
                XCTAssertLessThan(spark.delay + spark.duration + AgentCursorMotion.glide, AgentCursorMotion.longest)
            }
            // No side left bare: the largest gap between neighbouring sparks is under a quarter turn.
            let angles = sparks.map { ($0.angle.truncatingRemainder(dividingBy: 2 * .pi) + 2 * .pi).truncatingRemainder(dividingBy: 2 * .pi) }.sorted()
            let gaps = zip(angles, angles.dropFirst()).map { $1 - $0 } + [angles.first! + 2 * .pi - angles.last!]
            XCTAssertLessThan(gaps.max()!, .pi / 2, "seed \(seed)")
        }
        XCTAssertEqual(counts, Set(SparkBurst.counts), "every count in the range is used")
        XCTAssertEqual(SparkBurst.sparks(seed: 42), SparkBurst.sparks(seed: 42))
    }

    // MARK: the cursor and its window

    @MainActor
    private final class Screen {
        var made = 0
        var shown: [(AgentCursorPlacement, AgentCursorPlan, [Spark])] = []
        var hidden = 0
        var hops: [Bool] = []
    }

    @MainActor
    private final class FakeSurface: AgentCursorSurface {
        let screen: Screen
        init(_ screen: Screen) { self.screen = screen }
        func present(_ placement: AgentCursorPlacement, plan: AgentCursorPlan, sparks: [Spark]) { screen.shown.append((placement, plan, sparks)) }
        func hide() { screen.hidden += 1 }
    }

    private final class Clock: @unchecked Sendable {
        var now = Date(timeIntervalSince1970: 1000)
    }

    @MainActor
    private func cursor(_ screen: Screen, clock: Clock, reduceMotion: Bool = false) -> AgentCursor {
        AgentCursor(
            hop: { wait, work in MainActor.assumeIsolated { screen.hops.append(wait); work() } },
            makeSurface: { screen.made += 1; return FakeSurface(screen) },
            displays: { [CGRect(x: 0, y: 0, width: 1512, height: 982)] },
            reduceMotion: { reduceMotion },
            now: { clock.now },
            seed: { 7 }
        )
    }

    @MainActor
    func testWithTheSettingOffNoWindowIsEverMade() throws {
        let screen = Screen()
        let cursor = cursor(screen, clock: Clock())
        let paths: [String?] = [
            try control(#"{"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":0}"#),
            folder.appendingPathComponent("missing.json").path,
            nil,
        ]
        for path in paths {
            cursor.inputWillStart()
            cursor.actionLanded(at: CGPoint(x: 100, y: 100), click: true, controlPath: path)
        }
        try control(#"{"v":1,"stopped":false,"overlay":false}"#)
        cursor.actionLanded(at: CGPoint(x: 100, y: 100), click: true, controlPath: folder.appendingPathComponent("control.json").path)
        cursor.inputWillStart()
        XCTAssertEqual(screen.made, 0)
        XCTAssertTrue(screen.shown.isEmpty)
        XCTAssertTrue(screen.hops.isEmpty, "nothing is even sent to the main thread")
    }

    @MainActor
    func testTurnedOnItShowsTheRingWhereTheActionLandedAndHidesBeforeTheNextInput() throws {
        let screen = Screen()
        let clock = Clock()
        let cursor = cursor(screen, clock: clock)
        let path = try control(#"{"v":1,"stopped":false,"overlay":true}"#)

        cursor.inputWillStart()
        XCTAssertTrue(screen.hops.isEmpty, "nothing on screen yet: no wait for the main thread")
        cursor.actionLanded(at: CGPoint(x: 100, y: 50), click: true, controlPath: path)
        XCTAssertEqual(screen.made, 1)
        XCTAssertEqual(screen.shown.count, 1)
        XCTAssertEqual(screen.shown[0].0.point, CGPoint(x: 100, y: 932))
        XCTAssertTrue(screen.shown[0].1.burst)
        XCTAssertEqual(screen.shown[0].2, SparkBurst.sparks(seed: 7))
        XCTAssertEqual(screen.hops, [false], "drawing never blocks the request")

        // The next action, still within the showing: the ring leaves the screen first, waiting until it has.
        clock.now = clock.now.addingTimeInterval(0.5)
        cursor.inputWillStart()
        XCTAssertEqual(screen.hidden, 1)
        XCTAssertEqual(screen.hops.last, true)
        cursor.actionLanded(at: CGPoint(x: 300, y: 200), click: false, controlPath: path)
        XCTAssertEqual(screen.made, 1, "one window, reused")
        XCTAssertEqual(screen.shown.last?.1.from, CGPoint(x: 100, y: 932), "glides from the last point")
        XCTAssertEqual(screen.shown.last?.2, [], "no burst without a click")

        // However late the next input comes (the main thread may have been slow to draw or fade), a showing asked
        // for since the last hide is hidden before it: no guess at how long the fade takes.
        clock.now = clock.now.addingTimeInterval(60)
        cursor.inputWillStart()
        XCTAssertEqual(screen.hidden, 2)
        XCTAssertEqual(screen.hops.last, true)
        // Once hidden, nothing to hide and no wait.
        let hops = screen.hops.count
        cursor.inputWillStart()
        XCTAssertEqual(screen.hidden, 2)
        XCTAssertEqual(screen.hops.count, hops)

        // An action with no point, or a point on no display, shows nothing.
        cursor.actionLanded(at: nil, click: true, controlPath: path)
        cursor.actionLanded(at: CGPoint(x: 5000, y: 5000), click: true, controlPath: path)
        XCTAssertEqual(screen.shown.count, 2)
    }

    @MainActor
    func testWithReduceMotionTheRingShowsWithoutBurstOrGlide() throws {
        let screen = Screen()
        let cursor = cursor(screen, clock: Clock(), reduceMotion: true)
        let path = try control(#"{"overlay":true}"#)
        cursor.actionLanded(at: CGPoint(x: 100, y: 50), click: true, controlPath: path)
        cursor.actionLanded(at: CGPoint(x: 400, y: 450), click: true, controlPath: path)
        XCTAssertEqual(screen.shown.count, 2)
        for (_, plan, sparks) in screen.shown {
            XCTAssertNil(plan.from)
            XCTAssertFalse(plan.burst)
            XCTAssertEqual(sparks, [])
        }
    }
}
