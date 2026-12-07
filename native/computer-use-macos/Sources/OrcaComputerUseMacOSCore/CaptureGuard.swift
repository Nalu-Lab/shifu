import AppKit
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
        /// The point is no longer inside the target window as it is now (it moved within tolerance, or the point
        /// sits at its edge), so input there would reach the window behind it.
        case offTarget(point: CGPoint)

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
            case let .offTarget(point):
                return "\(describe(point)) is no longer inside the target window"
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
        // Within tolerance is not enough at the edge: the point itself must still be on the target.
        if let off = points.first(where: { !current[currentIndex].frame.contains($0) }) { return .offTarget(point: off) }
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

    /// For input routed by screen position (foreground HID events): the first window that lies over `point` above
    /// the target now, whether or not it was there at capture. A floating window the screenshot left out would
    /// otherwise receive a foreground drop. Nil when the target is gone too (the cover check reports that).
    public static func anyCover(current: [CaptureWindow], target: UInt32, point: CGPoint, ignoringPid: Int32? = nil, ignoringLayers: Set<Int> = []) -> UInt32? {
        guard let index = current.firstIndex(where: { $0.id == target }) else { return nil }
        return current[..<index].first {
            counts($0, ignoringPid: ignoringPid, ignoringLayers: ignoringLayers) && $0.frame.contains(point)
        }?.id
    }

    private static func counts(_ window: CaptureWindow, ignoringPid: Int32?, ignoringLayers: Set<Int>) -> Bool {
        window.alpha > 0.01 && window.pid != ignoringPid && !ignoringLayers.contains(window.layer)
    }
}

/// How a drag ended.
public enum DragFinish: Equatable, Sendable {
    case atDestination
    /// Nothing was pressed: just before mouse-down the screen no longer matched the capture.
    case notStarted
    /// Released short of the destination, where the pointer was, because the screen there no longer matched;
    /// what the partial drag did is unknown.
    case stoppedShort
    /// Released at the destination although the screen there changed during the final move (a drop target or a
    /// sheet opened); what the drop did is unknown.
    case releasedAfterChange
}

/// The moments a pointer action asks whether the screen still matches its capture, each as late as it can be.
public enum PointerCheckpoint: Equatable, Sendable {
    /// After any focus preparation, immediately before mouse-down. When it says no, nothing is pressed.
    case beforePress
    /// Before a drag's last move. When it says no, the drag is released where the pointer is.
    case beforeLastMove
    /// After a drag's final move and its pause, immediately before mouse-up. The release still happens (the button
    /// cannot stay down), in place, but the drag is reported as changed.
    case beforeRelease
}

/// The event order of a drag, shared by the background transport and its tests: press, ten moves, release, with a
/// capture check at each `PointerCheckpoint`. A drag is never moved back: what it already did cannot be undone safely.
public enum DragSequence {
    public enum Step: Equatable, Sendable {
        case down(CGPoint)
        case dragged(CGPoint)
        case up(CGPoint)
    }

    public static let moveCount = 10
    public static let movePauseMicroseconds: UInt32 = 10_000

    public static func points(from start: CGPoint, to end: CGPoint) -> [CGPoint] {
        (1...moveCount).map { step in
            let progress = CGFloat(step) / CGFloat(moveCount)
            return CGPoint(x: start.x + (end.x - start.x) * progress, y: start.y + (end.y - start.y) * progress)
        }
    }

    /// Every event, the early release included, is made before the button goes down: once it is down nothing can
    /// fail, so the drag always ends with a release. A failure to make an event sends nothing at all.
    public static func run<Event>(
        from start: CGPoint,
        to end: CGPoint,
        pressPauseMicroseconds: UInt32,
        stillCurrent: (PointerCheckpoint) -> Bool,
        make: (Step) throws -> Event,
        post: (Event) -> Void,
        pause: (UInt32) -> Void
    ) rethrows -> DragFinish {
        let points = points(from: start, to: end)
        let down = try make(.down(start))
        let moves = try points.map { try make(.dragged($0)) }
        // Released where the pointer is when the drag stops before its last move.
        let stopUp = try make(.up(points[points.count - 2]))
        let up = try make(.up(points[points.count - 1]))
        guard stillCurrent(.beforePress) else { return .notStarted }
        post(down)
        pause(pressPauseMicroseconds)
        for (index, move) in moves.enumerated() {
            if index == moves.count - 1, !stillCurrent(.beforeLastMove) {
                post(stopUp)
                return .stoppedShort
            }
            post(move)
            pause(movePauseMicroseconds)
        }
        let changed = !stillCurrent(.beforeRelease)
        post(up)
        return changed ? .releasedAfterChange : .atDestination
    }
}

/// How --restore-window brings a window forward. A guarded action (one checked against a capture) raises only the
/// verified running instance and its window: a bundle-wide reopen lets Launch Services pick another instance of the
/// same app.
public enum WindowRecoveryPlan {
    public enum Step: Equatable {
        case unhide
        /// Activates this process (NSRunningApplication), not the bundle, with these options. A guarded recovery
        /// passes none: `.activateAllWindows` would bring the app's other documents forward too.
        case activateInstance(NSApplication.ActivationOptions)
        /// `open -b <bundle>`: reopens whichever instance Launch Services chooses.
        case reopenBundle
        case raiseWindow
    }

    public static func steps(bundleId: String?, verifiedInstance: Bool) -> [Step] {
        var steps: [Step] = [.unhide, .activateInstance(verifiedInstance ? [] : [.activateAllWindows])]
        if bundleId != nil, !verifiedInstance { steps.append(.reopenBundle) }
        steps.append(.raiseWindow)
        return steps
    }
}

/// What a foreground request borrows from the person (front app, focused window, pointer), handed back only when
/// Shifu actually changed something. One rule for every foreground path:
/// - `prepare()` records the person's state just before the last recipient check (it may read AX, so never between
///   that check and the input);
/// - `arm()` marks restoration as owed at the first actual side effect (the first event posted, the first activation,
///   or the first AX action or write), even when the target already had focus;
/// - `finish` restores only when armed. A request refused before its first side effect touches nothing.
public final class ForegroundRestoreArming<State> {
    private let capture: () -> State
    public private(set) var state: State?
    public private(set) var isArmed = false

    public init(capture: @escaping () -> State) {
        self.capture = capture
    }

    /// Records the person's state now; a later call before arming records it again (the latest wins).
    public func prepare() {
        guard !isArmed else { return }
        state = capture()
    }

    /// Restoration is owed from here on. Records the state only if nothing was prepared.
    public func arm() {
        if state == nil { state = capture() }
        isArmed = true
    }

    public func finish<Report>(_ restore: (State) -> Report) -> Report? {
        guard isArmed, let state else { return nil }
        return restore(state)
    }
}

/// A guarded foreground click is raised once, by `CaptureTargetGate` after its check. Raising it again after the tree
/// walk could put the target back over a window the person brought forward meanwhile, and the final stacking check
/// would then pass. Unguarded clicks keep their raise after the read.
public enum ForegroundClickRecovery {
    public static func raisesAfterRead(guarded: Bool) -> Bool {
        !guarded
    }
}

/// The order every foreground side effect follows: record the person's state, run the last recipient check, mark
/// restoration owed, act. Nothing that reads AX or can block sits between the check and the action.
public enum ForegroundDispatch {
    public static func run<T>(
        prepare: () -> Void,
        check: () throws -> Void,
        arm: () -> Void,
        act: () throws -> T
    ) rethrows -> T {
        prepare()
        try check()
        arm()
        return try act()
    }
}

/// With a capture ID, an action that would raise its window (--restore-window) first resolves the requested window
/// without raising anything, checks it against the capture, and only then raises that verified window. On a
/// mismatch nothing is raised: the person's front window stays where it was.
public enum CaptureTargetGate {
    public static func raiseVerified<T>(
        resolveWithoutRaising: () throws -> UInt32,
        verify: (UInt32) throws -> Void,
        raise: (UInt32) throws -> T
    ) throws -> T {
        let window = try resolveWithoutRaising()
        try verify(window)
        return try raise(window)
    }
}
