import CoreGraphics
import Foundation

/// Conversions between window points and the pixels of a delivered screenshot.
public enum ScreenshotGeometry {
    /// A window-local frame in points as `[x, y, width, height]` in the delivered screenshot's pixels, rounded
    /// outward and clipped to the image. Nil when nothing of it is in the image.
    public static func pixelFrame(_ local: CGRect, scaleX: Double, scaleY: Double, imageWidth: Int, imageHeight: Int) -> [Int]? {
        guard local.width.isFinite, local.height.isFinite, local.minX.isFinite, local.minY.isFinite,
              local.width > 0, local.height > 0,
              scaleX > 0, scaleY > 0, imageWidth > 0, imageHeight > 0 else { return nil }
        let x0 = max(0, (Double(local.minX) * scaleX).rounded(.down))
        let y0 = max(0, (Double(local.minY) * scaleY).rounded(.down))
        let x1 = min(Double(imageWidth), (Double(local.maxX) * scaleX).rounded(.up))
        let y1 = min(Double(imageHeight), (Double(local.maxY) * scaleY).rounded(.up))
        guard x1 > x0, y1 > y0 else { return nil }
        return [Int(x0), Int(y0), Int(x1 - x0), Int(y1 - y0)]
    }

    public struct Crop: Equatable {
        /// The region kept, in window points.
        public let points: CGRect
        /// The same region in the captured image's pixels.
        public let pixels: CGRect
    }

    /// A zoom region in window points, clipped to the window, and the pixels it covers in a native capture of
    /// that window. Nil when the region is empty or wholly outside the window.
    public static func zoomCrop(region: CGRect, windowSize: CGSize, imageWidth: Int, imageHeight: Int) -> Crop? {
        guard windowSize.width > 0, windowSize.height > 0, imageWidth > 0, imageHeight > 0,
              // Signed size: CGRect.width standardizes a negative width into a region on the other side.
              region.size.width > 0, region.size.height > 0 else { return nil }
        let clipped = region.intersection(CGRect(origin: .zero, size: windowSize))
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        let sx = CGFloat(imageWidth) / windowSize.width
        let sy = CGFloat(imageHeight) / windowSize.height
        let x0 = max(0, (clipped.minX * sx).rounded(.down))
        let y0 = max(0, (clipped.minY * sy).rounded(.down))
        let x1 = min(CGFloat(imageWidth), (clipped.maxX * sx).rounded(.up))
        let y1 = min(CGFloat(imageHeight), (clipped.maxY * sy).rounded(.up))
        guard x1 > x0, y1 > y0 else { return nil }
        // Report the region the rounded pixels really cover, so pixel / scale + origin maps back exactly.
        let points = CGRect(x: x0 / sx, y: y0 / sy, width: (x1 - x0) / sx, height: (y1 - y0) / sy)
        return Crop(points: points, pixels: CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0))
    }

    /// The display a window belongs to: the one holding most of its area. Nil when it is on none of them.
    /// The index in `screens` (each screen's display ID, in `NSScreen.screens` order) of the display that `frame`
    /// (Quartz, global) covers most. Each display is looked up by its Quartz bounds (`quartzBounds`, from
    /// `CGDisplayBounds`), never its AppKit frame, whose vertical axis runs the other way.
    public static func screenIndex(for frame: CGRect, screens: [UInt32?], quartzBounds: (UInt32) -> CGRect) -> Int? {
        displayIndex(for: frame, displays: screens.map { $0.map(quartzBounds) ?? .null })
    }

    public static func displayIndex(for frame: CGRect, displays: [CGRect]) -> Int? {
        var best: (index: Int, area: CGFloat)?
        for (index, display) in displays.enumerated() {
            let overlap = frame.intersection(display)
            guard !overlap.isNull, overlap.width > 0, overlap.height > 0 else { continue }
            let area = overlap.width * overlap.height
            if best == nil || area > best!.area { best = (index, area) }
        }
        return best?.index
    }
}
