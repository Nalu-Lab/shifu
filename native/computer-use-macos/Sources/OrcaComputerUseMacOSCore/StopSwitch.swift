import Foundation

/// The person's stop switch (`control.json`), read between the steps of an action made of several (pages of a
/// scroll, the moves of a drag). The relay checks it before dispatch and passes its path and the stop generation the
/// request started under; a Stop since then, even one already resumed, cancels the remaining steps.
public struct StopSwitch: Sendable {
    public let path: String
    public let generation: UInt64

    public init(path: String, generation: UInt64) {
        self.path = path
        self.generation = generation
    }

    /// True when stopped, when a Stop happened since the request started, or when the file cannot be read.
    public func isStopped() -> Bool {
        let data: Data
        switch Self.read(path) {
        case .missing: return generation != 0   // Confirmed absent (ENOENT): the never-stopped state.
        case .unreadable: return true           // Any other failure (permissions, I/O, too large) counts as stopped.
        case .contents(let contents): data = contents
        }
        // As strict as the relay's reader: `stopped` a JSON boolean, `stopGeneration` absent or a whole number.
        guard data.count <= 64 * 1024,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let stoppedValue = object["stopped"] as? NSNumber, CFGetTypeID(stoppedValue) == CFBooleanGetTypeID() else { return true }
        let current: UInt64
        switch object["stopGeneration"] {
        case nil, is NSNull: current = 0
        case let number as NSNumber where CFGetTypeID(number) != CFBooleanGetTypeID() && number.doubleValue >= 0
                && number.doubleValue == number.doubleValue.rounded(): current = number.uint64Value
        default: return true
        }
        return stoppedValue.boolValue || current != generation
    }

    public static let code = "computer_stopped"

    enum ReadOutcome { case missing, unreadable, contents(Data) }

    /// Reads the switch, telling a file that is confirmed not there (ENOENT) from one that cannot be read: an
    /// inaccessible directory must not look like a switch that was never created.
    static func read(_ path: String, limit: Int = 64 * 1024) -> ReadOutcome {
        let fd = open(path, O_RDONLY | O_CLOEXEC)
        guard fd >= 0 else { return errno == ENOENT ? .missing : .unreadable }
        defer { close(fd) }
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 16 * 1024)
        while true {
            let count = Darwin.read(fd, &buffer, buffer.count)
            if count < 0 { return .unreadable }
            if count == 0 { return .contents(data) }
            data.append(buffer, count: count)
            if data.count > limit { return .unreadable }
        }
    }
}

/// A click once the helper has its fresh tree. The scan is always background-only (`scan(false)`: the observation
/// would otherwise raise the window itself, before any checkpoint), and the switch is read after it. A foreground
/// click then checks that no password or consent prompt is on screen, raises the window once, and reads the same
/// window again (`scan(false, first)`: pinned to the first read's process and window ID, never the caller's window
/// index, which the raise itself can reorder; with its sign-in check and fresh geometry; `verify` refuses a different
/// window):
/// activation can attach a sheet or move controls. The switch and the prompt check run once more before the click
/// (an AX action or pointer events). A Stop or a refusal at any of these points leaves the click unsent.
public enum GuardedClick {
    public static func perform<Snapshot, Result>(isStopped: () -> Bool, scan: (_ restoreWindow: Bool, _ pinnedTo: Snapshot?) throws -> Snapshot,
                                                 checkPrompt: () throws -> Void = {}, raise: ((Snapshot) -> Void)?,
                                                 verify: (_ before: Snapshot, _ after: Snapshot) throws -> Void = { _, _ in },
                                                 click: (Snapshot) throws -> Result) throws -> Result {
        var snapshot = try scan(false, nil)
        func checkpoint() throws {
            if isStopped() { throw StepwiseInput.Cancelled(completedSteps: 0, totalSteps: 1) }
        }
        try checkpoint()
        if let raise {
            try checkPrompt()
            raise(snapshot)
            let raised = try scan(false, snapshot)
            try verify(snapshot, raised)
            snapshot = raised
            try checkpoint()
            try checkPrompt()
        }
        return try click(snapshot)
    }
}

/// An AX action on an element: asking which actions it supports can block on the target app, so the last check (the
/// switch, a prompt) runs after that answer, immediately before the action. Returns false if it is not supported.
public enum CheckedAction {
    public static func perform(supported: () throws -> Bool, checkpoint: () throws -> Void, act: () throws -> Bool) throws -> Bool {
        guard try supported() else { return false }
        try checkpoint()
        return try act()
    }
}

public enum StepwiseInput {
    public struct Cancelled: Error, CustomStringConvertible, Equatable {
        public let completedSteps: Int
        public let totalSteps: Int
        public init(completedSteps: Int, totalSteps: Int) {
            self.completedSteps = completedSteps
            self.totalSteps = totalSteps
        }
        public var description: String {
            "the person stopped agents after \(completedSteps) of \(totalSteps) steps; the screen may have changed, observe before anything else"
        }
    }

    /// Runs `count` steps, checking `isStopped` before each. On a Stop it calls `release` (let go of any held button
    /// or key) and throws `Cancelled`; no further step is sent.
    public static func run(count: Int, isStopped: () -> Bool, release: (Int) -> Void = { _ in }, step: (Int) throws -> Void) throws {
        for index in 0..<count {
            if isStopped() {
                release(index)
                throw Cancelled(completedSteps: index, totalSteps: count)
            }
            try step(index)
        }
    }
}
