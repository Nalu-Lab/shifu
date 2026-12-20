import CoreGraphics
import XCTest
@testable import OrcaComputerUseMacOSCore

final class MenuBarStripTests: XCTestCase {
    private let policy = DisclosurePolicy(ownPid: 50, ownBundleId: "dev.longado.shifu.computer-use")
    private let levels: Set<Int> = [24, 25]

    func testTheStripIsTheMenuBarTheScreenReserves() {
        // A plain display, a display with a notch, a larger menu bar: the reserved height wins.
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 24, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 900), 24)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 37, safeAreaTop: 32, statusBarThickness: 24, displayHeight: 982), 37)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 30.5, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 1080), 31)
    }

    func testAHiddenMenuBarFallsBackToTheNotchOrTheStatusBar() {
        // The menu bar hides itself (or the display has none reserved): the strip where it appears.
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 0, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 1080), 24)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 0, safeAreaTop: 32, statusBarThickness: 24, displayHeight: 982), 32)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: -5, safeAreaTop: .nan, statusBarThickness: 22, displayHeight: 900), 22)
    }

    func testTheStripNeverReachesFurtherDownThanItsCap() {
        // Whatever the screen reports, never more than the strip: not half a display, not the whole of a small one.
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 500, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 1080), MenuBarStrip.maxHeight)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: .infinity, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 1080), 24)
        XCTAssertEqual(MenuBarStrip.height(menuBarInset: 40, safeAreaTop: 0, statusBarThickness: 24, displayHeight: 30), 30)
        let tall = MenuBarStrip.rect(display: CGRect(x: 0, y: 0, width: 1440, height: 900), height: 900)
        XCTAssertEqual(tall.height, MenuBarStrip.maxHeight)
    }

    func testTheStripIsTheTopOfItsOwnDisplay() {
        let main = CGRect(x: 0, y: 0, width: 1512, height: 982)
        XCTAssertEqual(MenuBarStrip.rect(display: main, height: 37), CGRect(x: 0, y: 0, width: 1512, height: 37))
        // A display to the left of the main one, and one above it: global points, top-left origin.
        let left = CGRect(x: -1920, y: 100, width: 1920, height: 1080)
        XCTAssertEqual(MenuBarStrip.rect(display: left, height: 24), CGRect(x: -1920, y: 100, width: 1920, height: 24))
        let above = CGRect(x: 200, y: -1440, width: 2560, height: 1440)
        XCTAssertEqual(MenuBarStrip.rect(display: above, height: 24), CGRect(x: 200, y: -1440, width: 2560, height: 24))
    }

    func testTheCaptureIsTheStripInDisplayPointsAtTheDisplaysScale() {
        // Retina with a notch: display-local, twice the points in pixels.
        XCTAssertEqual(MenuBarStrip.capture(display: CGRect(x: 0, y: 0, width: 1512, height: 982), height: 37, pixelScale: 2),
                       .init(sourceRect: CGRect(x: 0, y: 0, width: 1512, height: 37), pixelWidth: 3024, pixelHeight: 74))
        // A non-main display at scale 1: the source is still local to that display, never its global position.
        XCTAssertEqual(MenuBarStrip.capture(display: CGRect(x: -1920, y: 100, width: 1920, height: 1080), height: 24, pixelScale: 1),
                       .init(sourceRect: CGRect(x: 0, y: 0, width: 1920, height: 24), pixelWidth: 1920, pixelHeight: 24))
        // A fractional scale rounds up, so no pixel row of the strip is lost.
        XCTAssertEqual(MenuBarStrip.capture(display: CGRect(x: 0, y: 0, width: 1001, height: 700), height: 25, pixelScale: 1.5),
                       .init(sourceRect: CGRect(x: 0, y: 0, width: 1001, height: 25), pixelWidth: 1502, pixelHeight: 38))
        XCTAssertEqual(MenuBarStrip.capture(display: CGRect(x: 0, y: 0, width: 2560, height: 1440), height: 24, pixelScale: 3)?.pixelHeight, 72)
        XCTAssertNil(MenuBarStrip.capture(display: CGRect(x: 0, y: 0, width: 1440, height: 900), height: 0, pixelScale: 2))
        XCTAssertNil(MenuBarStrip.capture(display: CGRect(x: 0, y: 0, width: 1440, height: 900), height: 24, pixelScale: 0))
    }

    func testOnlyTheMenuBarsOwnWindowsInTheStripAreIncluded() {
        let strip = CGRect(x: 0, y: 0, width: 1440, height: 24)
        let clock = DisclosurePolicy.AppRef(pid: 10, bundleId: "com.apple.controlcenter")
        let editor = DisclosurePolicy.AppRef(pid: 11, bundleId: "com.apple.TextEdit")
        let vault = DisclosurePolicy.AppRef(pid: 12, bundleId: "com.1password.1password")
        let shifu = DisclosurePolicy.AppRef(pid: 13, bundleId: "dev.longado.shifu")
        let helper = DisclosurePolicy.AppRef(pid: 50, bundleId: "dev.longado.shifu.computer-use")
        let windows: [MenuBarStrip.Window] = [
            .init(id: 1, owner: clock, layer: 25, frame: CGRect(x: 1300, y: 0, width: 120, height: 24)),
            // Any app's status item, granted or not: the menu bar shows them all.
            .init(id: 2, owner: editor, layer: 25, frame: CGRect(x: 1200, y: 0, width: 30, height: 24)),
            // The menu bar itself, at the main menu level.
            .init(id: 3, owner: editor, layer: 24, frame: CGRect(x: 0, y: 0, width: 1440, height: 24)),
            // An ordinary window reaching into the strip (a full-screen app, an auto-hidden menu bar): left out.
            .init(id: 4, owner: editor, layer: 0, frame: CGRect(x: 0, y: 0, width: 1440, height: 900)),
            // A menu that opened from the bar (above the menu bar's levels) and a floating panel: left out.
            .init(id: 5, owner: editor, layer: 101, frame: CGRect(x: 10, y: 20, width: 200, height: 300)),
            .init(id: 6, owner: editor, layer: 3, frame: CGRect(x: 0, y: 0, width: 400, height: 50)),
            // Password managers, Shifu and this helper stay out, as in every capture; so does an unknown owner.
            .init(id: 7, owner: vault, layer: 25, frame: CGRect(x: 1100, y: 0, width: 30, height: 24)),
            .init(id: 8, owner: shifu, layer: 25, frame: CGRect(x: 1050, y: 0, width: 30, height: 24)),
            .init(id: 9, owner: helper, layer: 25, frame: CGRect(x: 1000, y: 0, width: 30, height: 24)),
            .init(id: 10, owner: nil, layer: 25, frame: CGRect(x: 950, y: 0, width: 30, height: 24)),
            // The same app's status item in another display's menu bar: not this strip.
            .init(id: 11, owner: clock, layer: 25, frame: CGRect(x: -200, y: 100, width: 120, height: 24)),
            // Touching the strip's bottom edge is not reaching into it.
            .init(id: 12, owner: clock, layer: 25, frame: CGRect(x: 0, y: 24, width: 30, height: 24)),
        ]
        XCTAssertEqual(MenuBarStrip.includedWindows(windows, strip: strip, levels: levels, policy: policy), [1, 2, 3])
    }

    func testANonMainDisplaysStripTakesItsOwnMenuBar() {
        let display = CGRect(x: -1920, y: 100, width: 1920, height: 1080)
        let strip = MenuBarStrip.rect(display: display, height: 24)
        let clock = DisclosurePolicy.AppRef(pid: 10, bundleId: "com.apple.controlcenter")
        let windows: [MenuBarStrip.Window] = [
            .init(id: 1, owner: clock, layer: 25, frame: CGRect(x: 1300, y: 0, width: 120, height: 24)),
            .init(id: 2, owner: clock, layer: 25, frame: CGRect(x: -200, y: 100, width: 120, height: 24)),
            .init(id: 3, owner: clock, layer: 24, frame: CGRect(x: -1920, y: 100, width: 1920, height: 24)),
        ]
        XCTAssertEqual(MenuBarStrip.includedWindows(windows, strip: strip, levels: levels, policy: policy), [2, 3])
    }

    func testTheGrantScopeIncludesTheMenuBarOnlyWhenSaid() {
        XCTAssertFalse(GrantScope(bundleIds: ["com.apple.TextEdit"]).menubar)
        XCTAssertTrue(GrantScope(bundleIds: [], menubar: true).menubar)
        // The menu bar is its own scope: it names no app, so it lets no app's windows through.
        XCTAssertFalse(GrantScope(bundleIds: [], menubar: true).contains(bundleId: "com.apple.controlcenter"))
    }
}
