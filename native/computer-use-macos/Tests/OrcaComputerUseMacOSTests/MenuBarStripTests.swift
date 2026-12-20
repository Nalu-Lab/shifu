import CoreGraphics
import XCTest
@testable import OrcaComputerUseMacOSCore

final class MenuBarStripTests: XCTestCase {
    private let policy = DisclosurePolicy(ownPid: 50, ownBundleId: "dev.longado.shifu.computer-use")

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

    func testTheStripIsCapturedThroughTheDisplayWithOnlyTheExcludedAppsLeftOut() {
        let clock = DisclosurePolicy.AppRef(pid: 10, bundleId: "com.apple.controlcenter")
        let editor = DisclosurePolicy.AppRef(pid: 11, bundleId: "com.apple.TextEdit")
        let vault = DisclosurePolicy.AppRef(pid: 12, bundleId: "com.1password.1password")
        let shifu = DisclosurePolicy.AppRef(pid: 13, bundleId: "dev.longado.shifu")
        let helper = DisclosurePolicy.AppRef(pid: 50, bundleId: "dev.longado.shifu.computer-use")
        let unnamed = DisclosurePolicy.AppRef(pid: 14, bundleId: nil)
        let filter = MenuBarStrip.filter(displayID: 2, applications: [clock, editor, vault, shifu, helper, unnamed], policy: policy)
        // The display, not a list of windows: whatever is on screen in the strip, ungranted apps' windows and the
        // Control Center that hosts other apps' icons included. Only the apps every capture leaves out are left out.
        XCTAssertEqual(filter, MenuBarStrip.Filter(displayID: 2, excludedApplications: [vault, shifu, helper]))
        XCTAssertEqual(MenuBarStrip.filter(displayID: 1, applications: [clock, editor], policy: policy).excludedApplications, [])
    }

    func testABlankStripIsACaptureThatDidNotWork() {
        func image(width: Int, height: Int, mark: Bool) -> CGImage {
            let context = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )!
            context.setFillColor(CGColor(red: 0.1, green: 0.1, blue: 0.1, alpha: 1))
            context.fill(CGRect(x: 0, y: 0, width: width, height: height))
            if mark {
                context.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
                context.fill(CGRect(x: width - 1, y: 0, width: 1, height: 1))
            }
            return context.makeImage()!
        }
        XCTAssertTrue(MenuBarStrip.isBlank(image(width: 3024, height: 74, mark: false)))
        XCTAssertFalse(MenuBarStrip.isBlank(image(width: 3024, height: 74, mark: true)), "one clock pixel is a strip")
        // An image with nothing drawn (transparent) is blank too.
        let empty = CGContext(data: nil, width: 40, height: 24, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.makeImage()!
        XCTAssertTrue(MenuBarStrip.isBlank(empty))
    }

    func testTheGrantScopeIncludesTheMenuBarOnlyWhenSaid() {
        XCTAssertFalse(GrantScope(bundleIds: ["com.apple.TextEdit"]).menubar)
        XCTAssertTrue(GrantScope(bundleIds: [], menubar: true).menubar)
        // The menu bar is its own scope: it names no app, so it lets no app's windows through.
        XCTAssertFalse(GrantScope(bundleIds: [], menubar: true).contains(bundleId: "com.apple.controlcenter"))
    }
}
