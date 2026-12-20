import CoreGraphics

/// The menu bar strip of one display, for `zoom --menubar` (issue #504): where it is, what a capture of it may
/// include, and its size in pixels. A screenshot of the strip shows every app's menu bar icons, the clock and
/// notification indicators, so it needs its own grant (`GrantScope.menubar`); it is never more than the strip.
public enum MenuBarStrip {
    /// The tallest strip ever captured, in points. A menu bar is 24 points (37 to 38 on a display with a notch);
    /// whatever the screen reports, a capture never reaches further down the display than this.
    public static let maxHeight: CGFloat = 64

    /// The strip's height in points. `menuBarInset` is the screen's frame top minus its visible frame top (the menu
    /// bar AppKit reserves; zero when the menu bar hides itself or the display has none), `safeAreaTop` the notch's
    /// inset, `statusBarThickness` the system status bar's height: the strip where the menu bar appears when it is not
    /// reserved. Clamped to `maxHeight` and to the display.
    public static func height(menuBarInset: CGFloat, safeAreaTop: CGFloat, statusBarThickness: CGFloat, displayHeight: CGFloat) -> CGFloat {
        let finite = { (value: CGFloat) -> CGFloat in value.isFinite && value > 0 ? value : 0 }
        let reported = finite(menuBarInset) > 0 ? finite(menuBarInset) : max(finite(safeAreaTop), finite(statusBarThickness))
        return min(reported, maxHeight, finite(displayHeight)).rounded(.up)
    }

    /// The strip in global points (top-left origin, as window frames and `CGDisplayBounds` use): the top `height`
    /// points of `display`.
    public static func rect(display: CGRect, height: CGFloat) -> CGRect {
        CGRect(x: display.minX, y: display.minY, width: display.width, height: min(max(height, 0), maxHeight, display.height))
    }

    /// What ScreenCaptureKit is asked for: the strip in display-local points (`sourceRect`) and the image size at the
    /// display's pixel scale. Nil when the strip is empty.
    public struct Capture: Equatable, Sendable {
        public let sourceRect: CGRect
        public let pixelWidth: Int
        public let pixelHeight: Int
    }

    public static func capture(display: CGRect, height: CGFloat, pixelScale: CGFloat) -> Capture? {
        let strip = rect(display: display, height: height)
        guard strip.width > 0, strip.height > 0, pixelScale.isFinite, pixelScale > 0 else { return nil }
        return Capture(
            sourceRect: CGRect(x: 0, y: 0, width: strip.width, height: strip.height),
            pixelWidth: Int((strip.width * pixelScale).rounded(.up)),
            pixelHeight: Int((strip.height * pixelScale).rounded(.up))
        )
    }

    /// One window as the capture engine lists it, with its level (`windowLayer`) and global frame.
    public struct Window: Equatable, Sendable {
        public let id: UInt32
        public let owner: DisclosurePolicy.AppRef?
        public let layer: Int
        public let frame: CGRect
        public init(id: UInt32, owner: DisclosurePolicy.AppRef?, layer: Int, frame: CGRect) {
            self.id = id
            self.owner = owner
            self.layer = layer
            self.frame = frame
        }
    }

    /// The windows a strip capture includes (include-only, listed at one moment): those at the menu bar's own levels
    /// (`levels`: the main menu and status item levels) that reach into `strip`. Any app's status item counts, granted
    /// or not, since the menu bar shows them all; an ordinary window that reaches into the strip (a full-screen app, an
    /// auto-hidden menu bar) does not, and nor does anything the disclosure policy excludes (password managers, Shifu
    /// and this helper) or a window whose owner the engine does not know.
    public static func includedWindows(_ windows: [Window], strip: CGRect, levels: Set<Int>, policy: DisclosurePolicy) -> [UInt32] {
        windows.compactMap { window in
            guard levels.contains(window.layer), let owner = window.owner, !policy.excludes(owner) else { return nil }
            let overlap = window.frame.intersection(strip)
            guard !overlap.isNull, overlap.width > 0, overlap.height > 0 else { return nil }
            return window.id
        }
    }

    /// What the helper refuses a strip capture with when the grant does not include the menu bar.
    public static let outsideGrantMessage = "the grant does not include the menu bar; nothing was captured. Ask again with shifu computer request --menubar (the person sees what the strip shows)"
}
