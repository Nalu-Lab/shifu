/// Foreground (--restore-window) clicks: HID taps behind a focused-recipient fence; background clicks use BackgroundInputTransport.
/// Pace down/up events or WindowServer can drop mouseUp.
public enum SyntheticMouseClickDelivery {
    public static let maxClickCount = 3

    public struct Recipient: Equatable, Sendable {
        public let ownerPID: Int32
        public let windowID: UInt32

        public init(ownerPID: Int32, windowID: UInt32) {
            self.ownerPID = ownerPID
            self.windowID = windowID
        }
    }

    public enum RecipientObservation: Equatable, Sendable {
        case focused(Recipient)
        case dismissed
        case unavailable

        var recipient: Recipient? {
            guard case let .focused(recipient) = self else { return nil }
            return recipient
        }
    }

    public enum FenceFailure: Error, Equatable {
        case recipientChanged(expected: Recipient, actual: Recipient?, deliveredPresses: Int)
        /// The screen no longer matched the capture just before a mouse-down or wheel event.
        case captureChanged(deliveredPresses: Int)
    }

    public enum Step: Equatable {
        case move
        case buttonDown(pressIndex: Int)
        case buttonUp(pressIndex: Int)
    }

    /// Pace events so WindowServer can route mouseUp.
    public static let interEventPauseMicroseconds: UInt32 = 50_000

    /// Paired presses use pressIndex as click state to register double/triple clicks.
    public static func steps(clickCount: Int) -> [Step] {
        var steps: [Step] = [.move]
        for press in 1...min(max(clickCount, 1), maxClickCount) {
            steps.append(.buttonDown(pressIndex: press))
            steps.append(.buttonUp(pressIndex: press))
        }
        return steps
    }

    /// Click state field value for a step; 0 leaves the field unset.
    public static func clickState(for step: Step) -> Int64 {
        switch step {
        case .move:
            return 0
        case let .buttonDown(pressIndex), let .buttonUp(pressIndex):
            return Int64(pressIndex)
        }
    }

    public static func uniqueWindowCandidate<Candidate>(
        from candidates: [Candidate],
        matching predicate: (Candidate) -> Bool
    ) -> Candidate? {
        var match: Candidate?
        for candidate in candidates where predicate(candidate) {
            guard match == nil else { return nil }
            match = candidate
        }
        return match
    }

    public static func deliverScroll<Event>(
        move: Event,
        wheel: Event,
        target: Recipient,
        currentObservation: () -> RecipientObservation,
        post: (Event) -> Void,
        pause: (UInt32) -> Void,
        stillCurrent: () -> Bool = { true }
    ) throws {
        try requireRecipient(target, currentObservation: currentObservation, stillCurrent: stillCurrent)
        // The move is global and can open hover UI: the capture must match before it, not only before the wheel.
        guard stillCurrent() else { throw FenceFailure.captureChanged(deliveredPresses: 0) }
        post(move)
        pause(interEventPauseMicroseconds)
        try requireRecipient(target, currentObservation: currentObservation, stillCurrent: stillCurrent)
        // After the move and its pause, immediately before the wheel: the window may have moved under the point.
        guard stillCurrent() else { throw FenceFailure.captureChanged(deliveredPresses: 0) }
        post(wheel)
    }

    /// `stillCurrent` is asked at each `PointerCheckpoint`: before mouse-down (no) means nothing is pressed; before
    /// the last move (no) means the drag stops where the pointer is and `stopUp` (a release at the last point
    /// reached) ends it; before mouse-up (no) means it is released in place and reported as changed. A drag is never
    /// moved back. Without `stopUp` the last-move checkpoint is skipped.
    ///
    /// Before the pointer moves and again before the press, the recipient, the stop switch and `checkPrompt` (no
    /// password or consent prompt) are checked too: refused or stopped there, nothing is pressed. While the button is
    /// held, a Stop lets go where the pointer is (`releases[i]`, before move `i`), and each move and the release first
    /// check that the target is still the recipient where the pointer goes next (`observeAt`) and that no prompt has
    /// opened; otherwise the button is let go where it is, and the error says the drag may already have had an
    /// effect (`deliveredPresses: 1`).
    @discardableResult
    public static func deliverDrag<Event>(
        move: Event,
        down: Event,
        dragged: [Event],
        up: Event,
        releases: [Event] = [],
        isStopped: () -> Bool = { false },
        target: Recipient,
        currentObservation: () -> RecipientObservation,
        observeAt: ((Int) -> RecipientObservation)? = nil,
        checkPrompt: () throws -> Void = {},
        post: (Event) -> Void,
        pause: (UInt32) -> Void,
        stopUp: Event? = nil,
        stillCurrent: (PointerCheckpoint) -> Bool = { _ in true }
    ) throws -> DragFinish {
        let cancelled = StepwiseInput.Cancelled(completedSteps: 0, totalSteps: dragged.count)
        try requireRecipient(target, currentObservation: currentObservation) { stillCurrent(.beforePress) }
        if isStopped() { throw cancelled }
        try checkPrompt()
        // The move is global and can open hover UI: both ends must still match before it.
        guard stillCurrent(.beforePress) else { return .notStarted }
        post(move)
        try requireRecipient(target, currentObservation: currentObservation) { stillCurrent(.beforePress) }
        if isStopped() { throw cancelled }
        try checkPrompt()
        guard stillCurrent(.beforePress) else { return .notStarted }
        post(down)
        pause(interEventPauseMicroseconds)
        func release(_ index: Int) { post(releases.indices.contains(index) ? releases[index] : up) }
        func fence(_ upcoming: Int) throws {
            try requireRecipient(target, currentObservation: { observeAt?(upcoming) ?? currentObservation() }, deliveredPresses: 1)
            try checkPrompt()
        }
        for (index, event) in dragged.enumerated() {
            if isStopped() {
                release(index)
                throw StepwiseInput.Cancelled(completedSteps: index, totalSteps: dragged.count)
            }
            do { try fence(index) } catch { release(index); throw error }
            if index == dragged.count - 1, let stopUp, !stillCurrent(.beforeLastMove) {
                post(stopUp)
                return .stoppedShort
            }
            post(event)
            pause(DragSequence.movePauseMicroseconds)
        }
        do { try fence(dragged.count) } catch { post(up); throw error }
        // `up` is at the destination, where the final move left the pointer: released in place either way.
        let changed = !stillCurrent(.beforeRelease)
        post(up)
        return changed ? .releasedAfterChange : .atDestination
    }

    /// A capture that no longer matches explains a focus change better (a sheet or popover opened), so it is asked
    /// first and its error wins.
    private static func requireRecipient(
        _ target: Recipient, currentObservation: () -> RecipientObservation, deliveredPresses: Int = 0,
        stillCurrent: () -> Bool = { true }
    ) throws {
        let observation = currentObservation()
        guard observation == .focused(target) else {
            if !stillCurrent() { throw FenceFailure.captureChanged(deliveredPresses: deliveredPresses) }
            throw FenceFailure.recipientChanged(expected: target, actual: observation.recipient, deliveredPresses: deliveredPresses)
        }
    }

    public static func deliver<Event>(
        clickCount: Int,
        target: Recipient,
        currentObservation: () -> RecipientObservation,
        makeEvent: (Step) throws -> Event,
        post: (Event) -> Void,
        pause: (UInt32) -> Void,
        stillCurrent: () -> Bool = { true },
        isStopped: () -> Bool = { false },
        checkPrompt: (_ deliveredPresses: Int) throws -> Void = { _ in }
    ) throws {
        let pressCount = min(max(clickCount, 1), maxClickCount)
        // Every event first: a failure to make one sends nothing, so no click lands half-done.
        let move = try makeEvent(.move)
        let pairs = try (1...pressCount).map { index in
            (down: try makeEvent(.buttonDown(pressIndex: index)), up: try makeEvent(.buttonUp(pressIndex: index)))
        }
        // Checked before the move too: the move is a global event, and over another window it can open hover UI.
        try requireRecipient(target, currentObservation: currentObservation, stillCurrent: stillCurrent)
        // The move can open hover UI: no Stop and no prompt may have arrived since the caller's last check.
        if isStopped() { throw StepwiseInput.Cancelled(completedSteps: 0, totalSteps: pressCount) }
        try checkPrompt(0)
        guard stillCurrent() else { throw FenceFailure.captureChanged(deliveredPresses: 0) }
        post(move)
        pause(interEventPauseMicroseconds)
        for pressIndex in 1...pressCount {
            // A Stop between the presses of a double or triple click: each press already went down and up together,
            // so no button is held; no further press is sent.
            if isStopped() { throw StepwiseInput.Cancelled(completedSteps: pressIndex - 1, totalSteps: pressCount) }
            let beforeDown = currentObservation()
            guard beforeDown == .focused(target) else {
                // A capture that no longer matches explains the change better, and carries the effect.
                if !stillCurrent() { throw FenceFailure.captureChanged(deliveredPresses: pressIndex - 1) }
                throw FenceFailure.recipientChanged(
                    expected: target,
                    actual: beforeDown.recipient,
                    deliveredPresses: pressIndex - 1
                )
            }
            // A password or consent prompt can open between presses while the target stays focused and uncovered
            // at the click point: the next press is not sent.
            try checkPrompt(pressIndex - 1)
            // Immediately before each mouse-down: the move, or an earlier press, can move the window or open a sheet.
            guard stillCurrent() else { throw FenceFailure.captureChanged(deliveredPresses: pressIndex - 1) }
            let (down, up) = pairs[pressIndex - 1]
            post(down)
            pause(interEventPauseMicroseconds)
            post(up)
            let afterUp = currentObservation()
            // A final mouse-up may dismiss the target, but an unavailable probe is unsafe.
            let finalDismissal = pressIndex == pressCount && afterUp == .dismissed
            guard afterUp == .focused(target) || finalDismissal else {
                if !stillCurrent() { throw FenceFailure.captureChanged(deliveredPresses: pressIndex) }
                throw FenceFailure.recipientChanged(
                    expected: target,
                    actual: afterUp.recipient,
                    deliveredPresses: pressIndex
                )
            }
            pause(interEventPauseMicroseconds)
        }
    }
}
