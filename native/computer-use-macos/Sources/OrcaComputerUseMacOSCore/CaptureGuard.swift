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
    /// The window the screenshot showed (a window capture or a window zoom). A display capture has none and is
    /// never a record: its ID is for looking, not for aiming (`CaptureStore.registerDisplay`).
    public let subjectWindow: UInt32
    /// What the image covered, in global points: the window, the zoomed region or the display.
    public let region: CGRect?
    /// When a capture ID stops authorizing input, checked again at every check up to the input itself (a slow
    /// tree walk can outlast it). Nil for an element index's baseline read, which has no lifetime of its own.
    public let expiresAt: Date?

    public init(namespace: String, createdAt: Date, windows: [CaptureWindow], subjectWindow: UInt32, region: CGRect? = nil, expiresAt: Date? = nil) {
        self.namespace = namespace
        self.createdAt = createdAt
        self.windows = windows
        self.subjectWindow = subjectWindow
        self.region = region
        self.expiresAt = expiresAt
    }
}

public enum CaptureRedeemFailure: Error, Equatable, Sendable {
    case unknown
    case expired
    case used
    /// A display screenshot or display zoom: it shows what is on screen, not which window a point reaches, so no
    /// input is aimed by it (a front window's pixels can sit over the window the action names).
    case display

    public var message: String {
        switch self {
        case .unknown: return "is not a screenshot this session took (or it was taken too long ago)"
        case .expired: return "is older than \(Int(CaptureStore.lifetime)) seconds"
        case .used: return "was already used by an earlier action; each capture ID is good for one action"
        case .display: return "is a display screenshot or display zoom, which is for looking, not for aiming"
        }
    }

    /// The error code an input action is refused with.
    public var code: String { self == .display ? "display_capture_not_actionable" : "stale_capture" }

    /// What the caller does next.
    public var hint: String {
        self == .display
            ? "Observe the target window (get-app-state, or zoom with its window ID) and use that capture's captureId"
            : "Observe again and use the new screenshot's captureId"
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
        let namespace: String
        let createdAt: Date
        /// Nil for a display capture, which no input can redeem.
        let record: CaptureRecord?
        var used: Bool
    }

    private var entries: [String: Entry] = [:]
    private var order: [String] = []

    public init() {}

    public var count: Int { entries.count }

    /// A window capture or window zoom: its ID can aim one coordinate action at that window.
    public mutating func register(_ record: CaptureRecord, id: String) {
        insert(Entry(namespace: record.namespace, createdAt: record.createdAt, record: record, used: false), id: id)
    }

    /// A display screenshot or display zoom: its ID is known (so an input naming it hears why it is refused) but
    /// never validates input.
    public mutating func registerDisplay(namespace: String, createdAt: Date, id: String) {
        insert(Entry(namespace: namespace, createdAt: createdAt, record: nil, used: false), id: id)
    }

    private mutating func insert(_ entry: Entry, id: String) {
        prune(now: entry.createdAt)
        if entries[id] == nil { order.append(id) }
        entries[id] = entry
        while order.count > Self.capacity {
            entries.removeValue(forKey: order.removeFirst())
        }
    }

    /// Checks the ID and marks it used, whether or not the action then goes ahead.
    public mutating func redeem(_ id: String, namespace: String, now: Date) -> Result<CaptureRecord, CaptureRedeemFailure> {
        prune(now: now)
        guard var entry = entries[id], entry.namespace == namespace else { return .failure(.unknown) }
        guard let record = entry.record else { return .failure(.display) }
        guard !entry.used else { return .failure(.used) }
        entry.used = true
        entries[id] = entry
        guard now.timeIntervalSince(entry.createdAt) <= Self.lifetime else { return .failure(.expired) }
        return .success(record)
    }

    private mutating func prune(now: Date) {
        order.removeAll { id in
            guard let entry = entries[id], now.timeIntervalSince(entry.createdAt) <= Self.retention else {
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
        /// The capture ID's lifetime ran out before the input.
        case expired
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
            case .expired:
                return "the capture expired (older than \(Int(CaptureStore.lifetime)) seconds) before the input was sent"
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
        ignoringLayers: Set<Int> = [],
        now: Date = Date()
    ) -> Outcome {
        if let expiresAt = record.expiresAt, now > expiresAt { return .expired }
        if record.subjectWindow != target { return .otherWindow(record.subjectWindow) }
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

    /// Every event, each early release included, is made before the button goes down: once it is down nothing can
    /// fail, so the drag always ends with exactly one release, at the pointer's last position. A failure to make an
    /// event sends nothing at all. `stop(i)` (the stop switch; it throws to stop) is asked before the press (nothing
    /// is sent) and before move `i` (the button is let go where the pointer is, and its error is thrown).
    public static func run<Event>(
        from start: CGPoint,
        to end: CGPoint,
        pressPauseMicroseconds: UInt32,
        stillCurrent: (PointerCheckpoint) -> Bool,
        make: (Step) throws -> Event,
        post: (Event) -> Void,
        pause: (UInt32) -> Void
    ) rethrows -> DragFinish {
        try run(from: start, to: end, pressPauseMicroseconds: pressPauseMicroseconds, stillCurrent: stillCurrent, stop: { _ in },
                make: make, post: post, pause: pause)
    }

    public static func run<Event>(
        from start: CGPoint,
        to end: CGPoint,
        pressPauseMicroseconds: UInt32,
        stillCurrent: (PointerCheckpoint) -> Bool,
        stop: (_ completedMoves: Int) throws -> Void,
        make: (Step) throws -> Event,
        post: (Event) -> Void,
        pause: (UInt32) -> Void
    ) rethrows -> DragFinish {
        let points = points(from: start, to: end)
        let down = try make(.down(start))
        let moves = try points.map { try make(.dragged($0)) }
        // `releases[i]` lets go where the pointer is before move `i` (the start, then each point reached); the last
        // one is also the release when the drag stops before its last move.
        let releases = try ([start] + points.dropLast()).map { try make(.up($0)) }
        let stopUp = releases[moves.count - 1]
        let up = try make(.up(points[points.count - 1]))
        guard stillCurrent(.beforePress) else { return .notStarted }
        try stop(0)
        post(down)
        pause(pressPauseMicroseconds)
        for (index, move) in moves.enumerated() {
            do { try stop(index) } catch {
                post(releases[index])
                throw error
            }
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

/// How an element-index click or scroll is dispatched. With --restore-window the target is raised while it is read,
/// which can hide a window the person brought over the element in the meantime, so a pixel fallback there is refused;
/// the background path, which raises nothing, keeps its stacking checks. Accessibility actions are unaffected.
public enum ElementDispatchRoute: Equatable, Sendable {
    case accessibility
    case pixels
    case refused

    public static func route(accessibilityAction: Bool, foreground: Bool) -> ElementDispatchRoute {
        if accessibilityAction { return .accessibility }
        return foreground ? .refused : .pixels
    }
}

/// An element-index click or scroll under --restore-window is decided from the caller's own read before anything
/// is raised: an index that read does not hold (never read, pruned or expired) is refused as `element_not_found`,
/// and one that would need pixels as `pixel_fallback_needs_background`.
public enum ForegroundElementPrecheck {
    public enum Decision: Equatable, Sendable {
        case proceed
        case elementNotFound
        case needsBackground
    }

    /// `offersAction` is nil when the caller's read has no record for the index.
    public static func decide(offersAction: Bool?, accessibilityPossible: Bool) -> Decision {
        guard let offersAction else { return .elementNotFound }
        return ElementDispatchRoute.route(accessibilityAction: accessibilityPossible && offersAction, foreground: true) == .refused
            ? .needsBackground : .proceed
    }
}

/// What each caller last actually received of a window: the stacking order a pixel-dispatched element index is
/// checked against. A response the caller may never see (any read inside a --wait-for loop, where only the last
/// response is kept) clears the entry instead of replacing it, so a window or sheet the caller never saw cannot
/// become an accepted cover.
public struct DeliveredBaselines {
    public struct Entry: Equatable {
        public let pid: Int32
        public let stack: [CaptureWindow]?
        public let at: Date
    }

    private var entries: [String: Entry] = [:]

    public init() {}

    public mutating func record(key: String, pid: Int32, stack: [CaptureWindow]?, mayDiscard: Bool, now: Date = Date()) {
        entries = entries.filter { now.timeIntervalSince($0.value.at) <= CaptureStore.retention }
        entries[key] = mayDiscard ? nil : Entry(pid: pid, stack: stack, at: now)
    }

    /// The baseline for an element index of this window, or nil when there is none to check against.
    public func baseline(key: String, pid: Int32) -> Entry? {
        guard let entry = entries[key], entry.pid == pid, entry.stack != nil else { return nil }
        return entry
    }
}

/// A capture target that quit or closed after its ID was spent reads as a changed screen.
public enum CaptureTargetLoss {
    public static let closedTargetCodes: Set<String> = ["app_not_found", "window_not_found", "window_stale"]

    public static func isClosedTarget(code: String) -> Bool {
        closedTargetCodes.contains(code)
    }

    /// A step that failed after the capture check passed (the hit test under a guarded click): the capture is checked
    /// again, and if it no longer matches (the target closed or moved) that is the error, `stale`, with its observe
    /// recovery. Without a capture, or while it still matches, the step's own error stands.
    public static func afterCheckPassed<T>(captureStillCurrent: (() -> Bool)?, stale: () -> Error, _ step: () throws -> T) throws -> T {
        do {
            return try step()
        } catch {
            if let captureStillCurrent, !captureStillCurrent() { throw stale() }
            throw error
        }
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

    private var recoveryClaimed = false

    public init(capture: @escaping () -> State) {
        self.capture = capture
    }

    /// The target is brought forward at most once per request, at its start. Every later window lookup is
    /// read-only, so the target is never raised again over an app the person chose after that first raise.
    public func claimRecovery() -> Bool {
        defer { recoveryClaimed = true }
        return !recoveryClaimed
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
