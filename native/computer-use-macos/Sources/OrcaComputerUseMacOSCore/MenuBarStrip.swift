import CoreGraphics

/// The menu bar strip of one display, for `zoom --menubar` (issue #504): where it is, what it is captured through and
/// its size in pixels. The capture is geometric: whatever is on screen inside the strip, so every app's menu bar icons,
/// the clock, notification indicators and the top edge of any window that reaches into the strip. That is why it needs
/// its own grant (`GrantScope.menubar`); it is never more than the strip.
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

    /// What the strip is captured through: the display itself, so everything on screen inside the strip, with the
    /// applications the disclosure policy excludes (Shifu, this helper, password managers and the other apps whose window
    /// reads are refused) left out by application. That leaves out their own windows only: a menu bar icon of theirs that
    /// another process draws (recent macOS hosts status items in Control Center) still shows.
    public struct Filter: Equatable, Sendable {
        public let displayID: UInt32
        public let excludedApplications: [DisclosurePolicy.AppRef]
    }

    public static func filter(displayID: UInt32, applications: [DisclosurePolicy.AppRef], policy: DisclosurePolicy) -> Filter {
        Filter(displayID: displayID, excludedApplications: applications.filter(policy.excludes))
    }

    /// Whether a captured strip is blank: no pixels, or every pixel the same colour. A menu bar always shows something
    /// (the clock, Control Center), so a flat strip is a capture that did not work: it is refused, never returned as a
    /// picture of nothing.
    public static func isBlank(_ image: CGImage) -> Bool {
        let (width, height) = (image.width, image.height)
        guard width > 0, height > 0 else { return true }
        var pixels = [UInt32](repeating: 0, count: width * height)
        let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(
                data: buffer.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard drawn, let first = pixels.first else { return true }
        return !pixels.contains { $0 != first }
    }

    /// What the helper refuses a strip capture with when the grant does not include the menu bar.
    public static let outsideGrantMessage = "the grant does not include the menu bar; nothing was captured. Ask again with shifu computer request --menubar (the person sees what the strip shows)"
}
