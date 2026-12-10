import CoreGraphics
import Foundation

// The agent cursor (docs/design/computer-use.md, PR F): a soft ring on screen where an agent's action landed, gliding
// from the last one, with a small spark burst on a click, gone within a second. Drawn by the helper in a click-through
// panel that never takes focus; off unless `control.json` says `"overlay": true`. Everything here is decided without a
// window, so it can be tested without one; the window itself (`AgentCursorSurface`) is in the helper's main.swift.

/// Whether the person turned the agent cursor on: only an explicit `"overlay": true` in `control.json` does. A
/// missing file, a missing key, anything but the JSON boolean `true`, or a file that cannot be read means off.
public enum AgentCursorSetting {
    public static func isOn(controlPath: String?) -> Bool {
        guard let controlPath, case let .contents(data) = StopSwitch.read(controlPath) else { return false }
        return isOn(data)
    }

    public static func isOn(_ data: Data) -> Bool {
        guard data.count <= 64 * 1024,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let value = object["overlay"] as? NSNumber, CFGetTypeID(value) == CFBooleanGetTypeID() else { return false }
        return value.boolValue
    }
}

/// Where the cursor is drawn: the panel covers the one display holding the point, and the point is given in that
/// panel's own coordinates (origin at its bottom left, y up, as Core Animation draws in an AppKit view).
public struct AgentCursorPlacement: Equatable, Sendable {
    /// Index of the display in the list `place` was given.
    public let display: Int
    /// The panel's frame in AppKit's global coordinates (origin at the main display's bottom left, y up).
    public let panelFrame: CGRect
    /// The point inside the panel.
    public let point: CGPoint
}

public enum AgentCursorGeometry {
    /// `point` is global and in Quartz coordinates (origin at the main display's top left, y down), as the helper's
    /// action targets are. `displays` are the displays' Quartz bounds (`CGDisplayBounds`); the main display is the one
    /// at the origin, and its height turns Quartz's y into AppKit's. Nil when the point is on no display.
    public static func place(_ point: CGPoint, displays: [CGRect]) -> AgentCursorPlacement? {
        guard point.x.isFinite, point.y.isFinite,
              let index = displays.firstIndex(where: { !$0.isNull && $0.width > 0 && $0.height > 0 && $0.contains(point) }),
              let main = displays.first(where: { $0.origin == .zero }) ?? displays.first else { return nil }
        let bounds = displays[index]
        let frame = CGRect(x: bounds.minX, y: main.height - bounds.maxY, width: bounds.width, height: bounds.height)
        return AgentCursorPlacement(display: index, panelFrame: frame, point: CGPoint(x: point.x - bounds.minX, y: bounds.maxY - point.y))
    }
}

/// How one showing moves: glide from where the ring last was, burst on a click, hold, fade. Never longer than a second.
public struct AgentCursorPlan: Equatable, Sendable {
    /// Where the glide starts, in the panel's coordinates; nil when the ring appears in place.
    public let from: CGPoint?
    public let glide: TimeInterval
    public let burst: Bool
    /// Fully shown after arriving, before the fade starts.
    public let hold: TimeInterval
    public let fade: TimeInterval
    public var total: TimeInterval { glide + hold + fade }
}

public enum AgentCursorMotion {
    public static let glide: TimeInterval = 0.22
    public static let hold: TimeInterval = 0.38
    public static let fade: TimeInterval = 0.35
    /// The ring glides from the last point only if it was shown this recently; a point from long ago is not "where the
    /// cursor was", so the ring appears in place instead.
    public static let glideMemory: TimeInterval = 3
    /// The longest a showing stays on screen.
    public static let longest: TimeInterval = glide + hold + fade

    /// `previous` is the last showing and when it was. With Reduce Motion on, the ring appears in place and nothing
    /// bursts; it still fades (a change of opacity is not motion).
    public static func plan(previous: (placement: AgentCursorPlacement, at: Date)?, next: AgentCursorPlacement, now: Date,
                            click: Bool, reduceMotion: Bool) -> AgentCursorPlan {
        var from: CGPoint?
        if !reduceMotion, let previous, previous.placement.display == next.display,
           previous.placement.panelFrame == next.panelFrame, now.timeIntervalSince(previous.at) < glideMemory,
           previous.placement.point != next.point {
            from = previous.placement.point
        }
        return AgentCursorPlan(from: from, glide: from == nil ? 0 : glide, burst: click && !reduceMotion,
                               hold: from == nil ? hold + glide : hold, fade: fade)
    }
}

/// One spark of a click's burst: it flies out from the point along `angle` for `distance` points, shrinking and
/// fading over `duration`, starting after `delay`.
public struct Spark: Equatable, Sendable {
    public let angle: Double
    public let distance: Double
    public let radius: Double
    public let duration: TimeInterval
    public let delay: TimeInterval
}

public enum SparkBurst {
    public static let counts = 8...14
    public static let distances = 16.0...32.0
    public static let radii = 1.2...2.4
    public static let durations = 0.42...0.58
    public static let delays = 0.0...0.05

    /// The sparks for one click, the same for the same seed: spread evenly around the point with a little jitter, so
    /// they never bunch on one side.
    public static func sparks(seed: UInt64) -> [Spark] {
        var random = SplitMix64(seed)
        let count = counts.lowerBound + Int(random.next() % UInt64(counts.count))
        let step = 2 * Double.pi / Double(count)
        let turn = random.unit() * step
        return (0..<count).map { index in
            Spark(angle: turn + Double(index) * step + (random.unit() - 0.5) * step * 0.6,
                  distance: random.value(in: distances), radius: random.value(in: radii),
                  duration: random.value(in: durations), delay: random.value(in: delays))
        }
    }

    struct SplitMix64 {
        private var state: UInt64
        init(_ seed: UInt64) { state = seed }
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
        /// In [0, 1).
        mutating func unit() -> Double { Double(next() >> 11) / Double(1 << 53) }
        mutating func value(in range: ClosedRange<Double>) -> Double { range.lowerBound + unit() * (range.upperBound - range.lowerBound) }
    }
}

/// The cursor panels of the helper's own processes (this one and the helpers of other relays, verified by their
/// code signature) are not windows the person can see or click: they ignore the mouse and fade within a second. They are left out
/// of the stacking order the helper checks captures and drops against, so one relay's cursor never makes another's
/// capture look covered. Only at the cursor's own window level: any other window of a helper (the permission window)
/// still counts.
public enum AgentCursorWindows {
    public static func removingCursorPanels(_ windows: [CaptureWindow], helperPids: Set<Int32>, level: Int) -> [CaptureWindow] {
        windows.filter { !(helperPids.contains($0.pid) && $0.layer == level) }
    }
}

/// The window the cursor is drawn in. The helper's is a click-through, non-activating panel; tests use a fake.
@MainActor
public protocol AgentCursorSurface: AnyObject {
    func present(_ placement: AgentCursorPlacement, plan: AgentCursorPlan, sparks: [Spark])
    /// Off screen at once, whatever it was showing.
    func hide()
}

/// Shows the cursor after each action that landed on a point, when the person turned it on. Called from the helper's
/// request threads; the window is made and drawn on the main thread (`hop`), and only once the setting is on: with
/// it off, no window is ever created.
public final class AgentCursor: @unchecked Sendable {
    /// Runs `work` on the main thread; `wait` blocks the caller until it has run.
    public typealias MainHop = @Sendable (_ wait: Bool, _ work: @escaping @MainActor @Sendable () -> Void) -> Void

    private let lock = NSLock()
    private let hop: MainHop
    private let makeSurface: @MainActor @Sendable () -> AgentCursorSurface
    private let displays: @MainActor @Sendable () -> [CGRect]
    private let reduceMotion: @MainActor @Sendable () -> Bool
    private let now: @Sendable () -> Date
    private let seed: @Sendable () -> UInt64
    // Main thread only.
    private var surface: AgentCursorSurface?
    private var last: (placement: AgentCursorPlacement, at: Date)?
    // Under `lock`: a showing was asked for and the main thread has not hidden it since. Set before the showing is
    // even queued and cleared only by a hide that ran after it, never by an estimate of how long the fade takes (the
    // main thread can be late).
    private var mayBeOnScreen = false

    public init(hop: @escaping MainHop,
                makeSurface: @escaping @MainActor @Sendable () -> AgentCursorSurface,
                displays: @escaping @MainActor @Sendable () -> [CGRect],
                reduceMotion: @escaping @MainActor @Sendable () -> Bool,
                now: @escaping @Sendable () -> Date = { Date() },
                seed: @escaping @Sendable () -> UInt64 = { UInt64.random(in: .min ... .max) }) {
        self.hop = hop
        self.makeSurface = makeSurface
        self.displays = displays
        self.reduceMotion = reduceMotion
        self.now = now
        self.seed = seed
    }

    /// Before input is sent: the cursor leaves the screen, so no window of the helper's lies under the point when the
    /// input is aimed and checked (a hit test that does not skip click-through windows would find it). Waits for the
    /// main thread only when a showing was asked for since the last such hide; the hide runs after any showing still
    /// queued, so none appears during the input. (Requests reach the helper one at a time, so no showing is asked
    /// for while this runs.)
    public func inputWillStart() {
        lock.lock()
        let shown = mayBeOnScreen
        lock.unlock()
        guard shown else { return }
        hop(true) { [self] in
            surface?.hide()
            lock.lock()
            mayBeOnScreen = false
            lock.unlock()
        }
    }

    /// After an action landed on `point` (global, Quartz), with `controlPath` the person's `control.json`.
    public func actionLanded(at point: CGPoint?, click: Bool, controlPath: String?) {
        guard let point, AgentCursorSetting.isOn(controlPath: controlPath) else { return }
        let at = now()
        let seed = seed()
        // Before the main thread draws: the next action hides it even if it comes first.
        lock.lock()
        mayBeOnScreen = true
        lock.unlock()
        hop(false) { [self] in
            guard let placement = AgentCursorGeometry.place(point, displays: displays()) else { return }
            let plan = AgentCursorMotion.plan(previous: last, next: placement, now: at, click: click, reduceMotion: reduceMotion())
            let surface = self.surface ?? makeSurface()
            self.surface = surface
            surface.present(placement, plan: plan, sparks: plan.burst ? SparkBurst.sparks(seed: seed) : [])
            last = (placement, at)
        }
    }
}
