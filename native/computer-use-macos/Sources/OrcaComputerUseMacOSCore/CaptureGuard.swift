import CoreGraphics
import Foundation

/// One on-screen window as the window server lists it, front to back. Frames are global points (top-left origin).
public struct CaptureWindow: Equatable, Sendable {
    public let id: UInt32
    public let pid: Int32
    public let layer: Int
    public let frame: CGRect
    public let alpha: Double

    public init(id: UInt32, pid: Int32, layer: Int, frame: CGRect, alpha: Double = 1) {
        self.id = id
        self.pid = pid
        self.layer = layer
        self.frame = frame
        self.alpha = alpha
    }
}

/// What the screen looked like when a screenshot was taken: enough to tell, before a coordinate action, whether
/// the window it aims at is still where it was and nothing new lies on top of the point.
public struct CaptureRecord: Equatable, Sendable {
    public let namespace: String
    public let createdAt: Date
    /// On-screen windows at capture time, front to back.
    public let windows: [CaptureWindow]
    /// The window the screenshot showed (a window capture or a zoom); nil for a display capture.
    public let subjectWindow: UInt32?
    /// What the image covered, in global points: the window, the zoomed region or the display.
    public let region: CGRect?

    public init(namespace: String, createdAt: Date, windows: [CaptureWindow], subjectWindow: UInt32? = nil, region: CGRect? = nil) {
        self.namespace = namespace
        self.createdAt = createdAt
        self.windows = windows
        self.subjectWindow = subjectWindow
        self.region = region
    }
}

public enum CaptureRedeemFailure: Error, Equatable, Sendable {
    case unknown
    case expired
    case used

    public var message: String {
        switch self {
        case .unknown: return "is not a screenshot this session took (or it was taken too long ago)"
        case .expired: return "is older than \(Int(CaptureStore.lifetime)) seconds"
        case .used: return "was already used by an earlier action; each capture ID is good for one action"
        }
    }
}

/// Capture IDs: one per delivered screenshot, good for one coordinate action within `lifetime`, and only in the
/// session that took the screenshot.
public struct CaptureStore: Sendable {
    public static let lifetime: TimeInterval = 60
    /// Kept a while past expiry, so a late caller hears "expired" rather than "unknown".
    public static let retention: TimeInterval = 600
    public static let capacity = 256

    private struct Entry: Sendable {
        let record: CaptureRecord
        var used: Bool
    }

    private var entries: [String: Entry] = [:]
    private var order: [String] = []

    public init() {}

    public var count: Int { entries.count }

    public mutating func register(_ record: CaptureRecord, id: String) {
        prune(now: record.createdAt)
        if entries[id] == nil { order.append(id) }
        entries[id] = Entry(record: record, used: false)
        while order.count > Self.capacity {
            entries.removeValue(forKey: order.removeFirst())
        }
    }

    /// Checks the ID and marks it used, whether or not the action then goes ahead.
    public mutating func redeem(_ id: String, namespace: String, now: Date) -> Result<CaptureRecord, CaptureRedeemFailure> {
        prune(now: now)
        guard var entry = entries[id], entry.record.namespace == namespace else { return .failure(.unknown) }
        guard !entry.used else { return .failure(.used) }
        entry.used = true
        entries[id] = entry
        guard now.timeIntervalSince(entry.record.createdAt) <= Self.lifetime else { return .failure(.expired) }
        return .success(entry.record)
    }

    private mutating func prune(now: Date) {
        order.removeAll { id in
            guard let entry = entries[id], now.timeIntervalSince(entry.record.createdAt) <= Self.retention else {
                entries.removeValue(forKey: id)
                return true
            }
            return false
        }
    }

    public static func newId() -> String {
        "cap_" + UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased().prefix(16)
    }
}

/// Compares the screen now with the screen at capture time, for the window an action targets and its points.
public enum CaptureCoverCheck {
    public enum Outcome: Equatable, Sendable {
        case unchanged
        /// The capture did not show this window at all.
        case targetNotInCapture
        /// The window is no longer on screen.
        case targetGone
        /// The window moved or changed size since the capture.
        case targetMoved
        /// A window that was not over this point at capture time is over it now (a sheet, dialog, popover...).
        case covered(by: UInt32, point: CGPoint)
        /// The screenshot showed another window than the one the action targets.
        case otherWindow(UInt32)
        /// The point lies outside what the screenshot showed.
        case outsideCapture(point: CGPoint)

        public var message: String {
            switch self {
            case .unchanged: return "the screen still matches the capture"
            case .targetNotInCapture: return "the capture does not show the target window"
            case .targetGone: return "the target window is no longer on screen"
            case .targetMoved: return "the target window moved or changed size since the capture"
            case let .covered(window, point):
                return "window \(window) now covers \(describe(point)), and it did not in the capture"
            case let .otherWindow(window):
                return "the capture shows window \(window), not the window this action targets"
            case let .outsideCapture(point):
                return "\(describe(point)) lies outside what the capture showed"
            }
        }
    }

    static let frameTolerance: CGFloat = 2

    /// Whether `stack` has `window` at `bounds`: a capture ID is only issued when the frame the guard will later
    /// compare against is the frame the image was taken at.
    public static func stack(_ stack: [CaptureWindow]?, shows window: UInt32, at bounds: CGRect) -> Bool {
        guard let frame = stack?.first(where: { $0.id == window })?.frame else { return false }
        return framesMatch(frame, bounds)
    }

    /// Formats any finite or infinite coordinate without converting it to an integer.
    static func describe(_ point: CGPoint) -> String {
        String(format: "(%.0f, %.0f)", Double(point.x), Double(point.y))
    }

    /// The global point a pixel fallback for an element dispatches at: the centre of its window-local frame.
    public static func elementCenter(localFrame: CGRect, windowFrame: CGRect) -> CGPoint {
        CGPoint(x: windowFrame.minX + localFrame.midX, y: windowFrame.minY + localFrame.midY)
    }

    static func framesMatch(_ lhs: CGRect, _ rhs: CGRect) -> Bool {
        abs(lhs.minX - rhs.minX) <= frameTolerance && abs(lhs.minY - rhs.minY) <= frameTolerance &&
            abs(lhs.width - rhs.width) <= frameTolerance && abs(lhs.height - rhs.height) <= frameTolerance
    }

    /// The whole check for a capture ID: the action must aim at what the screenshot showed (its window, inside
    /// its region), and the screen there must not have changed since.
    public static func check(
        record: CaptureRecord,
        current: [CaptureWindow],
        target: UInt32,
        points: [CGPoint],
        ignoringPid: Int32? = nil,
        ignoringLayers: Set<Int> = []
    ) -> Outcome {
        if let subject = record.subjectWindow, subject != target { return .otherWindow(subject) }
        if let region = record.region, let outside = points.first(where: { !region.contains($0) }) {
            return .outsideCapture(point: outside)
        }
        return check(captured: record.windows, current: current, target: target, points: points,
                     ignoringPid: ignoringPid, ignoringLayers: ignoringLayers)
    }

    /// `points` are global points. Windows of `ignoringPid` (the helper's own overlay) and windows on
    /// `ignoringLayers` (the drag image while a drag is under way) do not count as covering.
    public static func check(
        captured: [CaptureWindow],
        current: [CaptureWindow],
        target: UInt32,
        points: [CGPoint],
        ignoringPid: Int32? = nil,
        ignoringLayers: Set<Int> = []
    ) -> Outcome {
        guard let capturedIndex = captured.firstIndex(where: { $0.id == target }) else { return .targetNotInCapture }
        guard let currentIndex = current.firstIndex(where: { $0.id == target }) else { return .targetGone }
        guard framesMatch(captured[capturedIndex].frame, current[currentIndex].frame) else { return .targetMoved }
        let wasAbove = captured[..<capturedIndex]
        for point in points {
            for window in current[..<currentIndex] where counts(window, ignoringPid: ignoringPid, ignoringLayers: ignoringLayers)
                && window.frame.contains(point) {
                // Accepted only if that same window already counted and already lay over this very point.
                let seen = wasAbove.contains {
                    $0.id == window.id && counts($0, ignoringPid: ignoringPid, ignoringLayers: ignoringLayers) && $0.frame.contains(point)
                }
                if !seen { return .covered(by: window.id, point: point) }
            }
        }
        return .unchanged
    }

    private static func counts(_ window: CaptureWindow, ignoringPid: Int32?, ignoringLayers: Set<Int>) -> Bool {
        window.alpha > 0.01 && window.pid != ignoringPid && !ignoringLayers.contains(window.layer)
    }
}

/// How a drag ended. `stoppedShort` means it was released before the destination because the screen there no
/// longer matched the capture; what the partial drag did is unknown.
public enum DragFinish: Equatable, Sendable {
    case atDestination
    case stoppedShort
}
