import XCTest
@testable import OrcaComputerUseMacOSCore

final class AppProtectionTests: XCTestCase {
    func testPasswordManagersStayBlockedForReadsToo() {
        for bundle in ["com.1password.1password", "com.bitwarden.desktop", "com.apple.keychainaccess", "com.apple.Passwords"] {
            XCTAssertEqual(AppProtection.classify(bundleId: bundle), .blocked, bundle)
            XCTAssertEqual(AppProtection.blocked.refusal(method: "getAppState")?.code, "app_blocked", bundle)
        }
    }

    func testSecurityAndConsentPromptsTakeNoInputButCanBeRead() {
        let prompts = ["com.apple.SecurityAgent", "com.apple.UserNotificationCenter", "com.apple.LocalAuthentication.UIAgent",
                       "com.apple.tcc.AuthorizationPromptService", "com.apple.accessibility.universalAccessAuthWarn",
                       "com.apple.coreservices.uiagent", "com.apple.NetAuthAgent", "com.apple.systempreferences"]
        for bundle in prompts {
            let protection = AppProtection.classify(bundleId: bundle)
            XCTAssertEqual(protection, .securityPrompt, bundle)
            for method in AppProtection.inputMethods {
                XCTAssertEqual(protection?.refusal(method: method)?.code, "security_prompt_protected", "\(bundle) \(method)")
            }
            XCTAssertNil(protection?.refusal(method: "getAppState"), bundle)
            XCTAssertNil(protection?.refusal(method: "listWindows"), bundle)
            XCTAssertEqual(protection?.refusal(method: "getAppState", restoreWindow: true)?.code, "security_prompt_protected")
            XCTAssertEqual(protection?.refusal(method: "getAppState", briefForeground: true)?.code, "security_prompt_protected")
        }
        XCTAssertEqual(AppProtection.classify(bundleId: "COM.APPLE.SECURITYAGENT"), .securityPrompt, "bundle IDs are case-insensitive")
    }

    func testShifuItselfIsNeitherOperatedNorReadByAgents() {
        for bundle in ["dev.longado.shifu", "dev.longado.shifu.computer-use", "dev.longado.shifu.accept"] {
            let protection = AppProtection.classify(bundleId: bundle)
            XCTAssertEqual(protection, .shifu, bundle)
            XCTAssertEqual(protection?.refusesReads, true)
            for method in ["click", "pressKey", "getAppState", "listWindows"] {
                XCTAssertEqual(protection?.refusal(method: method)?.code, "shifu_protected", method)
            }
        }
        XCTAssertEqual(AppProtection.securityPrompt.refusesReads, false)
        XCTAssertNil(AppProtection.classify(bundleId: "dev.longado.shifuish"))
    }

    func testOrdinaryAppsAreNotProtected() {
        for bundle in ["com.apple.TextEdit", "com.apple.finder", "com.google.Chrome", "", nil] {
            XCTAssertNil(AppProtection.classify(bundleId: bundle), bundle ?? "nil")
        }
    }

    func testPromptWindowsAreRecognisedByBundleOrProcessNameButSettingsIsNotAPrompt() {
        XCTAssertTrue(AppProtection.isPromptAgent(bundleId: "com.apple.SecurityAgent", processName: nil))
        XCTAssertTrue(AppProtection.isPromptAgent(bundleId: nil, processName: "SecurityAgent"))
        XCTAssertTrue(AppProtection.isPromptAgent(bundleId: nil, processName: "coreautha"))
        XCTAssertFalse(AppProtection.isPromptAgent(bundleId: "com.apple.systempreferences", processName: "System Settings"))
        XCTAssertFalse(AppProtection.isPromptAgent(bundleId: "com.apple.TextEdit", processName: "TextEdit"))
    }
}

final class SecureInputPolicyTests: XCTestCase {
    /// A fake receiving element per route: the indexed target for set-value and indexed type-text, the focused
    /// element for everything else.
    private let secureFields: [(role: String?, subrole: String?)] = [("AXSecureTextField", nil), ("AXTextField", "AXSecureTextField")]

    func testEveryTextRouteIsRefusedIntoAPasswordField() {
        let routes: [(method: String, key: String?)] = [("setValue", nil), ("typeText", nil), ("pasteText", nil),
                                                         ("pressKey", "a"), ("pressKey", "Shift+A"), ("pressKey", "space"),
                                                         ("hotkey", "CmdOrCtrl+V"), ("pressKey", "cmd+v"), ("hotkey", "ctrl+y"),
                                                         ("pressKey", "Control+Y")]
        for field in secureFields {
            for route in routes {
                XCTAssertThrowsError(try SecureInputPolicy.validate(method: route.method, key: route.key, role: field.role, subrole: field.subrole),
                                     "\(route) into \(field)") { error in
                    XCTAssertEqual(error as? SecureInputPolicy.Refusal, SecureInputPolicy.Refusal())
                }
            }
        }
    }

    func testKeysThatDoNotTypeAndOrdinaryFieldsAreAllowed() {
        for field in secureFields {
            for key in ["Return", "Tab", "Escape", "CmdOrCtrl+A", "cmd+c", "left", "cmd+y"] {
                XCTAssertNoThrow(try SecureInputPolicy.validate(method: "pressKey", key: key, role: field.role, subrole: field.subrole), key)
            }
            XCTAssertNoThrow(try SecureInputPolicy.validate(method: "click", key: nil, role: field.role, subrole: field.subrole))
        }
        for method in ["setValue", "typeText", "pasteText"] {
            XCTAssertNoThrow(try SecureInputPolicy.validate(method: method, key: nil, role: "AXTextField", subrole: nil))
            XCTAssertNoThrow(try SecureInputPolicy.validate(method: method, key: nil, role: "AXTextArea", subrole: nil))
        }
    }

    func testAFieldNamedPasswordIsSecureOnEveryRouteWithoutASecureSubrole() {
        let named = [SecureInputPolicy.Field(role: "AXTextField", label: "Password"),
                     SecureInputPolicy.Field(role: "AXTextField", placeholder: "Enter your passcode"),
                     SecureInputPolicy.Field(role: "AXTextField", title: "One-time code"),
                     SecureInputPolicy.Field(role: "AXComboBox", label: "Verification code")]
        let routes: [(method: String, key: String?)] = [("setValue", nil), ("typeText", nil), ("pasteText", nil), ("pressKey", "a"), ("hotkey", "cmd+v")]
        for field in named {
            XCTAssertTrue(SecureInputPolicy.isSecure(field), "\(field)")
            for route in routes {
                XCTAssertThrowsError(try SecureInputPolicy.validate(method: route.method, key: route.key, field: field), "\(route) into \(field)")
            }
        }
        // The words count only on a text-like element, as in the snapshot's redaction.
        XCTAssertFalse(SecureInputPolicy.isSecure(SecureInputPolicy.Field(role: "AXButton", title: "Show password")))
        XCTAssertFalse(SecureInputPolicy.isSecure(SecureInputPolicy.Field(role: "AXTextField", label: "Email", placeholder: "name@example.com")))
    }

    func testTypingStopsWhenFocusMovesToAFieldWhoseSubroleCannotBeRead() {
        // The first character goes into an ordinary field; then focus moves to a field whose subrole read times out
        // (it is a password field, known only by that subrole).
        let ordinary: [String: SecureInputPolicy.AttributeRead] = ["AXRole": .value("AXTextField"), "AXSubrole": .value(nil)]
        let timingOut: [String: SecureInputPolicy.AttributeRead] = ["AXRole": .value("AXTextField"), "AXSubrole": .failed]
        var focused = ordinary
        var posted: [String] = []
        XCTAssertThrowsError(try KeyPairDelivery.deliver(["a-down", "a-up", "b-down", "b-up"], isStopped: { false }, checkRecipient: {
            let recipient = SecureInputPolicy.Field.read { focused[$0] ?? .value(nil) }
            try SecureInputPolicy.validate(method: "typeText", key: nil, recipient: recipient)
        }, post: { event in
            posted.append(event)
            if event == "a-up" { focused = timingOut }
        })) { XCTAssertEqual($0 as? SecureInputPolicy.UnknownRecipient, SecureInputPolicy.UnknownRecipient()) }
        XCTAssertEqual(posted, ["a-down", "a-up"])
        XCTAssertNil(SecureInputPolicy.Field.read { ["AXRole": .failed][$0] ?? .value(nil) }, "an unreadable role is unknown too")
    }

    func testTextWithNoKnownRecipientIsRefusedBeforeDelivery() {
        let routes: [(method: String, key: String?)] = [("typeText", nil), ("pasteText", nil), ("pressKey", "a"), ("pressKey", "space"), ("hotkey", "cmd+v")]
        for route in routes {
            XCTAssertThrowsError(try SecureInputPolicy.validate(method: route.method, key: route.key, recipient: nil), "\(route)") { error in
                XCTAssertEqual(error as? SecureInputPolicy.UnknownRecipient, SecureInputPolicy.UnknownRecipient())
            }
        }
        // Keys that do not type need no recipient; a known ordinary field takes text; a known password field does not.
        XCTAssertNoThrow(try SecureInputPolicy.validate(method: "pressKey", key: "Return", recipient: nil))
        XCTAssertNoThrow(try SecureInputPolicy.validate(method: "typeText", key: nil, recipient: .init(role: "AXTextField")))
        XCTAssertThrowsError(try SecureInputPolicy.validate(method: "typeText", key: nil, recipient: .init(role: "AXTextField"),
                                                            others: [SecureInputPolicy.Field(role: "AXTextField", label: "Password")]))
    }

    func testTypingStopsWhenTheRecipientCanNoLongerBeIdentified() {
        // The focus lookup works for the first character, then Accessibility stops answering.
        var lookups = 0
        var posted: [String] = []
        let lookup = { () -> SecureInputPolicy.Field? in
            lookups += 1
            return lookups == 1 ? SecureInputPolicy.Field(role: "AXTextField") : nil
        }
        XCTAssertThrowsError(try KeyPairDelivery.deliver(["a-down", "a-up", "b-down", "b-up"], isStopped: { false }, checkRecipient: {
            try SecureInputPolicy.validate(method: "typeText", key: nil, recipient: lookup())
        }, post: { posted.append($0) })) { XCTAssertEqual($0 as? SecureInputPolicy.UnknownRecipient, SecureInputPolicy.UnknownRecipient()) }
        XCTAssertEqual(posted, ["a-down", "a-up"])
    }

    func testNoControlOfASignInFormTakesInput() {
        let username = SecureInputPolicy.Field(role: "AXTextField", label: "User name")
        let password = SecureInputPolicy.Field(role: "AXTextField", subrole: "AXSecureTextField")
        let confirm = SecureInputPolicy.Field(role: "AXButton", title: "Sign In")
        let sheet = [username, password, confirm]
        XCTAssertTrue(SecureInputPolicy.holdsSecureField(sheet))
        // Neither the user name field (not itself secure) nor the confirm button is a password field.
        XCTAssertFalse(SecureInputPolicy.isSecure(username))
        XCTAssertFalse(SecureInputPolicy.isSecure(confirm))
        for method in ["setValue", "typeText", "pasteText", "pressKey", "click", "performSecondaryAction", "scroll", "drag", "hotkey"] {
            XCTAssertThrowsError(try SecureInputPolicy.validateWindow(method: method, holdsSecureField: true), method) { error in
                XCTAssertEqual(error as? SecureInputPolicy.SignInRefusal, SecureInputPolicy.SignInRefusal())
            }
        }
        XCTAssertNoThrow(try SecureInputPolicy.validateWindow(method: "getAppState", holdsSecureField: true), "reading it is allowed")
        XCTAssertFalse(SecureInputPolicy.holdsSecureField([username, confirm]))
        // A label about passwords is redacted like a field but does not make a help window a sign-in form.
        let label = SecureInputPolicy.Field(role: "AXStaticText", title: "Password requirements")
        XCTAssertTrue(SecureInputPolicy.isSecure(label))
        XCTAssertFalse(SecureInputPolicy.holdsSecureField([label, confirm]))
        XCTAssertTrue(SecureInputPolicy.holdsSecureField([SecureInputPolicy.Field(role: "AXTextField", placeholder: "Password")]))
        XCTAssertNoThrow(try SecureInputPolicy.validateWindow(method: "click", holdsSecureField: false))
    }

    /// A fixture accessibility tree: children, sheets (only under `AXSheets`) and the element's metadata.
    private final class Node {
        let field: SecureInputPolicy.Field
        var children: [Node]
        var sheets: [Node]
        init(_ field: SecureInputPolicy.Field, children: [Node] = [], sheets: [Node] = []) {
            self.field = field
            self.children = children
            self.sheets = sheets
        }
    }

    private func scan(_ window: Node, budget: Int = 4000) -> SecureFieldScan.Outcome {
        SecureFieldScan.scan(window, children: { $0.children }, sheets: { $0.sheets }, field: { $0.field }, budget: budget)
    }

    func testASignInSheetExposedOnlyAsASheetIsFound() {
        let sheet = Node(.init(role: "AXSheet"), children: [
            Node(.init(role: "AXTextField", label: "User name")),
            Node(.init(role: "AXTextField", subrole: "AXSecureTextField")),
            Node(.init(role: "AXButton", title: "Sign In")),
        ])
        let window = Node(.init(role: "AXWindow"), children: [Node(.init(role: "AXButton", title: "Save"))], sheets: [sheet])
        XCTAssertEqual(scan(window), .secureField)
        XCTAssertThrowsError(try SecureInputPolicy.validateWindow(method: "click", scan: scan(window))) {
            XCTAssertEqual($0 as? SecureInputPolicy.SignInRefusal, SecureInputPolicy.SignInRefusal())
        }
        window.sheets = []
        XCTAssertEqual(scan(window), .clear)
        XCTAssertNoThrow(try SecureInputPolicy.validateWindow(method: "click", scan: .clear))
    }

    func testAReadThatFailsBeforeThePasswordFieldLeavesTheWindowUnchecked() {
        // The app times out listing the sheet's children: the password field inside is never reached.
        let sheet = Node(.init(role: "AXSheet"), children: [Node(.init(role: "AXTextField", subrole: "AXSecureTextField"))])
        let window = Node(.init(role: "AXWindow"), children: [Node(.init(role: "AXButton", title: "OK"))], sheets: [sheet])
        let failingChildren: (Node) -> [Node]? = { $0 === sheet ? nil : $0.children }
        XCTAssertEqual(SecureFieldScan.scan(window, children: failingChildren, sheets: { $0.sheets }, field: { $0.field }), .incomplete)
        XCTAssertEqual(SecureFieldScan.scan(window, children: { $0.children }, sheets: { $0 === window ? nil : $0.sheets }, field: { $0.field }), .incomplete)
        XCTAssertEqual(SecureFieldScan.scan(window, children: { $0.children }, sheets: { $0.sheets }, field: { $0 === sheet ? nil : $0.field }), .incomplete)
        XCTAssertThrowsError(try SecureInputPolicy.validateWindow(method: "click", scan: .incomplete))
    }

    func testAFieldWhoseSubroleReadTimesOutLeavesTheWindowUnchecked() {
        // Role and children read fine; the field is secure only by its subrole, and that read times out.
        var reads: [String: SecureInputPolicy.AttributeRead] = ["AXSubrole": .value("AXSecureTextField"), "AXTitle": .value(nil),
                                                                 "AXDescription": .value(nil), "AXPlaceholderValue": .value(nil), "AXPlaceholder": .value(nil)]
        XCTAssertEqual(SecureInputPolicy.Field.read(role: "AXTextField") { reads[$0] ?? .value(nil) }?.subrole, "AXSecureTextField")
        reads["AXSubrole"] = .failed
        XCTAssertNil(SecureInputPolicy.Field.read(role: "AXTextField") { reads[$0] ?? .value(nil) })
        let field = Node(.init(role: "AXTextField"))
        let window = Node(.init(role: "AXWindow"), children: [Node(.init(role: "AXButton", title: "Submit")), field])
        let outcome = SecureFieldScan.scan(window, children: { $0.children }, sheets: { $0.sheets }, field: { node in
            node === field ? SecureInputPolicy.Field.read(role: "AXTextField") { reads[$0] ?? .value(nil) } : node.field
        })
        XCTAssertEqual(outcome, .incomplete, "the scan passed a field it could not classify")
    }

    func testAWindowTooLargeToCheckTakesNoInput() {
        // A long page: the Submit button comes first, the password field after more elements than the budget.
        let filler = (0..<50).map { _ in Node(.init(role: "AXStaticText", title: "row")) }
        let window = Node(.init(role: "AXWindow"), children: [Node(.init(role: "AXButton", title: "Submit"))] + filler
                          + [Node(.init(role: "AXTextField", label: "Password"))])
        XCTAssertEqual(scan(window, budget: 20), .incomplete)
        XCTAssertEqual(scan(window), .secureField, "read to the end, the field is there")
        for method in ["click", "setValue", "pressKey", "scroll"] {
            XCTAssertThrowsError(try SecureInputPolicy.validateWindow(method: method, scan: .incomplete), method) {
                XCTAssertEqual($0 as? SecureInputPolicy.UncheckedWindow, SecureInputPolicy.UncheckedWindow())
            }
        }
        XCTAssertNoThrow(try SecureInputPolicy.validateWindow(method: "getAppState", scan: .incomplete), "reads still work")
        // Too deep counts as unchecked too.
        var deep = Node(.init(role: "AXGroup"))
        for _ in 0..<70 { deep = Node(.init(role: "AXGroup"), children: [deep]) }
        XCTAssertEqual(scan(deep), .incomplete)
    }

    func testForegroundInputWaitsWhileAPromptIsOnScreenOrCannotBeRuledOut() {
        let editor = PromptCheck.Window(bundleId: "com.apple.TextEdit", ownerName: "TextEdit", alpha: 1, size: CGSize(width: 800, height: 600))
        let prompt = PromptCheck.Window(bundleId: nil, ownerName: "SecurityAgent", alpha: 1, size: CGSize(width: 400, height: 200))
        XCTAssertEqual(PromptCheck.scan([editor]), .none)
        XCTAssertEqual(PromptCheck.scan([editor, prompt]), .prompt("SecurityAgent"))
        XCTAssertEqual(PromptCheck.scan(nil), .unknown, "WindowServer gave no list")
        XCTAssertNoThrow(try PromptCheck.validateForegroundInput(.none, during: "typing"))
        for outcome in [PromptCheck.Outcome.prompt("SecurityAgent"), .unknown] {
            XCTAssertThrowsError(try PromptCheck.validateForegroundInput(outcome, during: "typing"), "\(outcome)")
        }
        // Between typed pairs too: the list fails after the first character, and nothing more is sent.
        var lists: [[PromptCheck.Window]?] = [[editor], nil]
        var posted: [String] = []
        XCTAssertThrowsError(try KeyPairDelivery.deliver(["a-down", "a-up", "b-down", "b-up"], isStopped: { false }, checkRecipient: {
            try PromptCheck.validateForegroundInput(PromptCheck.scan(lists.removeFirst()), during: "the rest of the keys")
        }, post: { posted.append($0) })) { XCTAssertTrue($0 is PromptCheck.Refusal) }
        XCTAssertEqual(posted, ["a-down", "a-up"])
    }

    func testAMalformedChordIsNeverSelectAll() {
        XCTAssertTrue(KeyChord.isSelectAll("CmdOrCtrl+A"))
        XCTAssertTrue(KeyChord.isSelectAll(" cmd + a "))
        for spec in ["cmd+x+a", "a", "shift+a", "cmd+", "x+cmd+a"] { XCTAssertFalse(KeyChord.isSelectAll(spec), spec) }
    }

    func testTheCheckReadsTheChordTheHelperDelivers() {
        XCTAssertEqual(KeyChord.parse(" Cmd + S "), KeyChord.Parsed(modifiers: ["cmd"], key: "s"))
        for ambiguous in [" cmd+a+b", "cmd+", "+a", "x+v+cmd", "shift"] { XCTAssertNil(KeyChord.parse(ambiguous), ambiguous) }
        // With spaces the modifier still counts as one (and the helper sends Cmd-A, which is not typing).
        XCTAssertFalse(SecureInputPolicy.keyEntersText(" cmd +a"))
        XCTAssertTrue(SecureInputPolicy.keyEntersText("x+v+cmd"), "an ambiguous chord counts as text")
        XCTAssertThrowsError(try SecureInputPolicy.validate(method: "pressKey", key: "q+cmd+v", role: "AXSecureTextField", subrole: nil))
    }

    func testAKeyTheRecordCannotNameCountsAsTyping() {
        XCTAssertTrue(SecureInputPolicy.keyEntersText("secretword"))
        XCTAssertFalse(SecureInputPolicy.keyEntersText("Return"))
        XCTAssertFalse(SecureInputPolicy.keyEntersText("CmdOrCtrl+S"))
    }

    func testTargetsInTextFieldsAreNamedByRoleOnly() {
        XCTAssertEqual(ActionTarget.name(role: "AXButton", subrole: nil, title: "Save", label: nil), "Save")
        XCTAssertEqual(ActionTarget.name(role: "AXButton", subrole: nil, title: nil, label: "Close"), "Close")
        XCTAssertNil(ActionTarget.name(role: "AXTextField", subrole: nil, title: "typed words", label: nil))
        XCTAssertNil(ActionTarget.name(role: "AXGroup", subrole: "AXSecureTextField", title: "hunter2", label: nil))
        // A role that could not be read (a transient AX failure on a text field): its title may be its text.
        XCTAssertNil(ActionTarget.name(role: nil, subrole: nil, title: "Dear Bank, my account number is 4417-0091", label: nil))
        XCTAssertNil(ActionTarget.name(role: nil, subrole: nil, title: nil, label: "Dear Bank, my account number is 4417-0091"))
        XCTAssertEqual(ActionTarget.name(role: "AXButton", subrole: nil, title: String(repeating: "x", count: 80), label: nil)?.count, 61)
    }
}

final class StopSwitchTests: XCTestCase {
    private func control(_ json: String?) throws -> String {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("stop-\(UUID().uuidString).json").path
        if let json { try json.write(toFile: path, atomically: true, encoding: .utf8) }
        return path
    }

    func testAnUnreadableSwitchBetweenStepsCountsAsStoppedNotMissing() throws {
        // The switch's folder becomes inaccessible between steps: open fails with EACCES, not ENOENT.
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stop-dir-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer {
            chmod(folder.path, 0o700)
            try? FileManager.default.removeItem(at: folder)
        }
        let path = folder.appendingPathComponent("control.json").path
        try #"{"stopped":false,"stopGeneration":0}"#.write(toFile: path, atomically: true, encoding: .utf8)
        let stop = StopSwitch(path: path, generation: 0)
        var pages: [Int] = []
        XCTAssertThrowsError(try StepwiseInput.run(count: 3, isStopped: stop.isStopped) { page in
            pages.append(page)
            chmod(folder.path, 0o000)
        }) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertEqual(pages, [0], "an unreadable switch at generation zero let the next step through")
        chmod(folder.path, 0o700)
        // Only a switch confirmed absent is the never-stopped state.
        try FileManager.default.removeItem(atPath: path)
        XCTAssertFalse(stop.isStopped())
        XCTAssertTrue(StopSwitch(path: path, generation: 1).isStopped(), "a missing file cannot be a later generation")
    }

    func testADoubleClickStoppedAfterTheFirstReleaseSendsNoSecondPress() {
        // Foreground (HID) delivery.
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 42, windowID: 7)
        var posted: [SyntheticMouseClickDelivery.Step] = []
        var stopped = false
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 2, target: target, currentObservation: { .focused(target) }, makeEvent: { $0 },
            post: { step in
                posted.append(step)
                if case .buttonUp = step { stopped = true }
            }, pause: { _ in }, isStopped: { stopped })) { error in
            XCTAssertEqual(error as? StepwiseInput.Cancelled, StepwiseInput.Cancelled(completedSteps: 1, totalSteps: 2))
        }
        XCTAssertEqual(posted, [.move, .buttonDown(pressIndex: 1), .buttonUp(pressIndex: 1)], "the button was released and not pressed again")
        // Background delivery.
        var presses: [Int64] = []
        stopped = false
        let stop = { (done: Int) throws in if stopped { throw StepwiseInput.Cancelled(completedSteps: done, totalSteps: 3) } }
        XCTAssertThrowsError(try BackgroundInputTransport.gatedPresses(clickCount: 3, stillCurrent: { true }, stop: stop, make: { ($0, $0) }) { down, _ in
            presses.append(down)
            stopped = true
        }) { XCTAssertEqual($0 as? StepwiseInput.Cancelled, StepwiseInput.Cancelled(completedSteps: 1, totalSteps: 3)) }
        XCTAssertEqual(presses, [1])
        presses = []
        stopped = false
        XCTAssertEqual(try BackgroundInputTransport.gatedPresses(clickCount: 3, stillCurrent: { true }, stop: stop, make: { ($0, $0) }) { down, _ in
            presses.append(down)
        }, 3)
        XCTAssertEqual(presses, [1, 2, 3])
    }

    func testAStopDuringTheWindowScanLeavesTheClickUnsentAndTheWindowWhereItWas() throws {
        let path = try control(#"{"stopped":false,"stopGeneration":0}"#)
        let stop = StopSwitch(path: path, generation: 0)
        var activations = 0
        var pressed = false
        // The observation as the helper runs it: asked to restore the window, it activates the app during its scan.
        func observe(_ restoreWindow: Bool, stopDuringInventory: Bool) throws -> String {
            if stopDuringInventory { try #"{"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8) }
            if restoreWindow { activations += 1 }
            return activations > 0 ? "raised window" : "window"
        }
        let raise = { (_: String) in activations += 1 }
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: stop.isStopped, scan: { restore, _ in try observe(restore, stopDuringInventory: true) },
                                                      raise: raise) { _ in pressed = true }) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertEqual(activations, 0, "the app was activated after the Stop")
        XCTAssertFalse(pressed, "AXPress was performed")
        // A Stop while the window is raised: the click is not sent.
        try #"{"stopped":false,"stopGeneration":0}"#.write(toFile: path, atomically: true, encoding: .utf8)
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: stop.isStopped, scan: { restore, _ in try observe(restore, stopDuringInventory: false) }, raise: { _ in
            try? #"{"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8)
        }) { _ in pressed = true })
        XCTAssertFalse(pressed)
        // Running: one activation (the raise, not the scan), and the click gets the window as read after the raise.
        try #"{"stopped":false,"stopGeneration":0}"#.write(toFile: path, atomically: true, encoding: .utf8)
        activations = 0
        XCTAssertEqual(try GuardedClick.perform(isStopped: stop.isStopped, scan: { restore, _ in try observe(restore, stopDuringInventory: false) }, raise: raise) { $0 },
                       "raised window")
        XCTAssertEqual(activations, 1)
    }

    private struct SignInSheet: Error {}
    private struct PromptOnScreen: Error {}

    func testActivationThatAttachesAPasswordSheetToAVisibleWindowRefusesTheClick() {
        // The window is already on screen; activating the app attaches a password sheet to it. The read after the
        // raise (with its sign-in check) refuses, so the click does not use the tree read before activation.
        var activated = false
        var pressed = false
        let scan = { (_: Bool, _: String?) throws -> String in
            if activated { throw SignInSheet() }
            return "visible window"
        }
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: { false }, scan: scan, raise: { _ in activated = true }) { _ in pressed = true }) {
            XCTAssertTrue($0 is SignInSheet)
        }
        XCTAssertFalse(pressed, "clicked with the security scan from before activation")
        // Activation that brings a different window forward: refused by `verify`.
        var raised = false
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: { false }, scan: { _, _ in raised ? "window 8" : "window 7" }, raise: { _ in raised = true },
                                                      verify: { before, after in if before != after { throw SignInSheet() } }) { _ in pressed = true })
        XCTAssertFalse(pressed)
        // A prompt on screen before the raise: the window is not raised at all.
        activated = false
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: { false }, scan: scan, checkPrompt: { throw PromptOnScreen() },
                                                      raise: { _ in activated = true }) { _ in pressed = true }) { XCTAssertTrue($0 is PromptOnScreen) }
        XCTAssertFalse(activated, "raised while a prompt was on screen")
        XCTAssertFalse(pressed)
    }

    func testTheReadAfterTheRaiseIsPinnedToTheWindowTheFirstReadFound() throws {
        // Two equal-ranked windows; the caller asked for index 1 (the rear one), and raising it moves it to index 0.
        var order = ["front", "rear"]
        var pressed: String?
        let scan = { (_: Bool, pinned: String?) -> String in pinned.map { id in order.first { $0 == id }! } ?? order[1] }
        let verify = { (before: String, after: String) throws in if before != after { throw SignInSheet() } }
        let clicked = try GuardedClick.perform(isStopped: { false }, scan: scan, raise: { raised in order = [raised, "front"] },
                                               verify: verify) { window -> String in pressed = window; return window }
        XCTAssertEqual(clicked, "rear")
        XCTAssertEqual(pressed, "rear", "the click went to the window that took the index after the raise")
        // The pinned read still runs the full checks: a sign-in sheet on the raised window refuses.
        order = ["front", "rear"]
        pressed = nil
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: { false }, scan: { _, pinned in
            if pinned != nil { throw SignInSheet() }
            return order[1]
        }, raise: { _ in }, verify: verify) { pressed = $0 })
        XCTAssertNil(pressed)
    }

    func testAStopDuringTheScanWhileThePersonSwitchesAppsRestoresNothing() throws {
        // The person's desktop as the restore code would see and change it.
        var frontApp = "Mail"
        var reactivations: [String] = []
        var pointerWarps = 0
        let restore = { (app: String) -> String in reactivations.append(app); pointerWarps += 1; return "restored" }
        let path = try control(#"{"stopped":false,"stopGeneration":0}"#)
        let stop = StopSwitch(path: path, generation: 0)
        let arming = ForegroundRestoreArming { frontApp }
        // During the background scan the person switches to Shifu and presses Stop.
        XCTAssertThrowsError(try GuardedClick.perform(isStopped: stop.isStopped, scan: { _, _ -> String in
            frontApp = "Shifu"
            try #"{"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8)
            return "window"
        }, raise: { _ in arming.prepare(); arming.arm() }) { _ in arming.arm() }) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertNil(arming.finish(restore), "restored focus for a request that never borrowed it")
        XCTAssertEqual(reactivations, [])
        XCTAssertEqual(pointerWarps, 0)
        // A request that raised the window owes the person their app back: the one in front just before the raise.
        try #"{"stopped":false,"stopGeneration":0}"#.write(toFile: path, atomically: true, encoding: .utf8)
        frontApp = "Mail"
        let raisedArming = ForegroundRestoreArming { frontApp }
        _ = try GuardedClick.perform(isStopped: stop.isStopped, scan: { _, _ in "window" }, raise: { _ in
            raisedArming.prepare(); raisedArming.arm(); frontApp = "Target"
        }) { _ in raisedArming.arm() }
        XCTAssertEqual(raisedArming.finish(restore), "restored")
        XCTAssertEqual(reactivations, ["Mail"])
    }

    func testAStopOrPromptBeforeTheClickMovesNothing() {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 42, windowID: 7)
        var posted: [SyntheticMouseClickDelivery.Step] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 1, target: target, currentObservation: { .focused(target) }, makeEvent: { $0 },
            post: { posted.append($0) }, pause: { _ in }, isStopped: { true })) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 1, target: target, currentObservation: { .focused(target) }, makeEvent: { $0 },
            post: { posted.append($0) }, pause: { _ in }, checkPrompt: { _ in throw PromptOnScreen() })) { XCTAssertTrue($0 is PromptOnScreen) }
        XCTAssertEqual(posted, [], "the pointer moved after a Stop or with a prompt on screen")
    }

    func testDesktopStateLeavesOutEveryAppWhoseWindowsMayNotBeRead() {
        let policy = DisclosurePolicy(ownPid: 1, ownBundleId: "dev.longado.shifu.computer-use")
        let protected = ["com.apple.Passwords", "com.apple.keychainaccess", "dev.longado.shifu", "dev.longado.shifu.desktop", "com.1password.1password"]
        let owners = protected.enumerated().map { DisclosurePolicy.AppRef(pid: Int32(100 + $0.offset), bundleId: $0.element) }
        let editor = DisclosurePolicy.AppRef(pid: 200, bundleId: "com.apple.TextEdit")
        // The window list (title, owner and ID come only from shown windows).
        let windows = (owners + [editor]).enumerated().map { DisclosurePolicy.WindowRef(id: UInt32(10 + $0.offset), owner: $0.element) }
        XCTAssertEqual(policy.shownWindows(engineWindows: windows), [UInt32(10 + owners.count)])
        // frontmostApp.
        for owner in owners { XCTAssertNil(policy.shownFrontmost(owner), "\(owner.bundleId!) shown as the front app") }
        XCTAssertEqual(policy.shownFrontmost(editor), editor)
        XCTAssertNil(policy.shownFrontmost(nil))
        // System Settings is readable in the background (it is protected from input only).
        XCTAssertFalse(policy.excludes(.init(pid: 300, bundleId: "com.apple.systempreferences")))
    }

    func testAPromptThatOpensBetweenThePressesOfADoubleClickStopsTheSecondPress() {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 42, windowID: 7)
        var posted: [SyntheticMouseClickDelivery.Step] = []
        var promptOpen = false
        // The target stays focused and uncovered at the click point throughout.
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliver(
            clickCount: 2, target: target, currentObservation: { .focused(target) }, makeEvent: { $0 },
            post: { step in
                posted.append(step)
                if case .buttonUp = step { promptOpen = true }
            }, pause: { _ in }, checkPrompt: { delivered in
                if promptOpen { XCTAssertEqual(delivered, 1); throw PromptOnScreen() }
            })) { XCTAssertTrue($0 is PromptOnScreen) }
        XCTAssertEqual(posted, [.move, .buttonDown(pressIndex: 1), .buttonUp(pressIndex: 1)])
    }

    func testSwitchStates() throws {
        XCTAssertFalse(StopSwitch(path: try control(nil), generation: 0).isStopped(), "no file: never stopped")
        XCTAssertTrue(StopSwitch(path: try control(nil), generation: 2).isStopped(), "file gone after stops")
        XCTAssertFalse(StopSwitch(path: try control(#"{"v":1,"stopped":false,"stopGeneration":3}"#), generation: 3).isStopped())
        XCTAssertTrue(StopSwitch(path: try control(#"{"v":1,"stopped":true,"stopGeneration":3}"#), generation: 3).isStopped())
        XCTAssertTrue(StopSwitch(path: try control(#"{"v":1,"stopped":false,"stopGeneration":4}"#), generation: 3).isStopped(), "stopped and resumed since")
        XCTAssertTrue(StopSwitch(path: try control("{broken"), generation: 0).isStopped(), "unreadable counts as stopped")
        XCTAssertTrue(StopSwitch(path: try control(#"{"stopped":0,"stopGeneration":0}"#), generation: 0).isStopped(), "0 is not false")
        XCTAssertTrue(StopSwitch(path: try control(#"{"stopped":false,"stopGeneration":"0"}"#), generation: 0).isStopped())
        XCTAssertTrue(StopSwitch(path: try control(#"{"stopped":false,"stopGeneration":1.5}"#), generation: 1).isStopped())
        XCTAssertFalse(StopSwitch(path: try control(#"{"stopped":false}"#), generation: 0).isStopped())
    }

    func testAStopAfterTheFirstPageSendsNoSecondPage() throws {
        let path = try control(#"{"v":1,"stopped":false,"stopGeneration":0}"#)
        let stop = StopSwitch(path: path, generation: 0)
        var pages = 0
        var released: [Int] = []
        XCTAssertThrowsError(try StepwiseInput.run(count: 5, isStopped: stop.isStopped, release: { released.append($0) }) { _ in
            pages += 1
            try #"{"v":1,"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8)
        }) { error in
            XCTAssertEqual(error as? StepwiseInput.Cancelled, StepwiseInput.Cancelled(completedSteps: 1, totalSteps: 5))
        }
        XCTAssertEqual(pages, 1)
        XCTAssertEqual(released, [1])
    }

    private struct WindowChanged: Error {}

    func testTypingStopsWhenAnotherWindowOfTheSameAppBecomesKey() {
        // One app, two document windows: the first pair lands, then window 2 becomes key and nothing more is sent.
        var keyWindow = 1
        var posted: [String] = []
        let events = ["h-down", "h-up", "i-down", "i-up", "!-down", "!-up"]
        XCTAssertThrowsError(try KeyPairDelivery.deliver(events, isStopped: { false }, checkRecipient: {
            guard keyWindow == 1 else { throw WindowChanged() }
        }, post: { event in
            posted.append(event)
            if event == "h-up" { keyWindow = 2 }
        })) { XCTAssertTrue($0 is WindowChanged) }
        XCTAssertEqual(posted, ["h-down", "h-up"])
    }

    private let target = BackgroundInputTransport.Target(pid: 42, windowID: 1, windowFrame: .zero)

    func testBackgroundTypingStopsWhenTheAppsFocusedWindowChanges() {
        // The production pair delivery: no recipient callback, only its own key-window check.
        var state = BackgroundInputTransport.KeyWindowState(appActive: true, focusedWindowID: 1)
        var posted: [String] = []
        XCTAssertThrowsError(try BackgroundInputTransport.deliverKeyPairs(
            ["h-down", "h-up", "i-down", "i-up"], to: target, wasActive: true, isStopped: { false }, keyWindow: { state },
            checkRecipient: {}, post: { event in
                posted.append(event)
                if event == "h-up" { state.focusedWindowID = 2 }
            })) { XCTAssertEqual($0 as? BackgroundInputTransport.Failure, .targetWindowNotKey) }
        XCTAssertEqual(posted, ["h-down", "h-up"])
    }

    func testBackgroundTypingIntoAnInactiveAppStopsWhenThePersonBringsItForward() {
        var state = BackgroundInputTransport.KeyWindowState(appActive: false, focusedWindowID: 7)
        var posted: [String] = []
        // In the background, Shifu's key-window scope is what counts: the app's own idea of its focused window does not.
        XCTAssertNoThrow(try BackgroundInputTransport.deliverKeyPairs(["a-down", "a-up", "b-down", "b-up"], to: target, wasActive: false,
            isStopped: { false }, keyWindow: { state }, checkRecipient: {}, post: { posted.append($0) }))
        XCTAssertEqual(posted.count, 4)
        posted = []
        XCTAssertThrowsError(try BackgroundInputTransport.deliverKeyPairs(["a-down", "a-up", "b-down", "b-up"], to: target, wasActive: false,
            isStopped: { false }, keyWindow: { state }, checkRecipient: {}, post: { event in
                posted.append(event)
                if event == "a-up" { state.appActive = true }
            })) { XCTAssertEqual($0 as? BackgroundInputTransport.Failure, .targetWindowNotKey) }
        XCTAssertEqual(posted, ["a-down", "a-up"])
    }

    func testAShortcutGoesNowhereIfAnotherWindowCameForwardDuringSetup() {
        // The person brought window 2 of the same app forward while the key-window setup slept: Cmd+W sends nothing.
        let state = BackgroundInputTransport.KeyWindowState(appActive: true, focusedWindowID: 2)
        var posted: [String] = []
        XCTAssertThrowsError(try BackgroundInputTransport.deliverChord(["cmd-down", "w-down", "w-up", "cmd-up"], to: target, wasActive: false,
            keyWindow: { state }, checkRecipient: {}, post: { posted.append($0) })) {
            XCTAssertEqual($0 as? BackgroundInputTransport.Failure, .targetWindowNotKey)
        }
        XCTAssertEqual(posted, [])
        XCTAssertNoThrow(try BackgroundInputTransport.deliverChord(["cmd-down", "w-down", "w-up", "cmd-up"], to: target, wasActive: true,
            keyWindow: { .init(appActive: true, focusedWindowID: 1) }, checkRecipient: {}, post: { posted.append($0) }))
        XCTAssertEqual(posted.count, 4, "the chord goes out whole")
    }

    func testAStopBetweenPairsEndsTypingWithNoKeyHeld() {
        var stopped = false
        var posted: [String] = []
        XCTAssertThrowsError(try KeyPairDelivery.deliver(["a-down", "a-up", "b-down", "b-up"], isStopped: { stopped }, checkRecipient: {},
                                                          post: { posted.append($0); stopped = true })) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertEqual(posted, ["a-down", "a-up"])
    }

    func testAStoppedDragLetsGoWhereThePointerIsAndMovesNoFurther() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        var posted: [String] = []
        var moves = 0
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1", "drag2", "drag3"], up: "up-at-end",
            releases: ["up-at-start", "up-after-1", "up-after-2"],
            isStopped: { moves >= 2 },
            target: target, currentObservation: { .focused(target) },
            post: { posted.append($0); if $0.hasPrefix("drag") { moves += 1 } }, pause: { _ in }
        ))
        XCTAssertEqual(posted, ["move", "down", "drag1", "drag2", "up-after-2"])
    }

    func testADragLetsGoWhereItIsWhenTheRecipientChangesAfterTheFirstMove() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        let other = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 10)
        var posted: [String] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1", "drag2", "drag3"], up: "up-at-end",
            releases: ["up-at-start", "up-after-1", "up-after-2"],
            target: target, currentObservation: { posted.contains("drag1") ? .focused(other) : .focused(target) },
            post: { posted.append($0) }, pause: { _ in }
        )) { error in
            // The error says one press went down, so the drag may already have had an effect.
            XCTAssertEqual(error as? SyntheticMouseClickDelivery.FenceFailure,
                           .recipientChanged(expected: target, actual: other, deliveredPresses: 1))
        }
        XCTAssertEqual(posted, ["move", "down", "drag1", "up-after-1"], "the button was let go where the pointer was")
    }

    func testADragStopsShortOfADestinationAnotherWindowCovers() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        let cover = SyntheticMouseClickDelivery.Recipient(ownerPID: 8, windowID: 30)
        var posted: [String] = []
        // The source window stays focused and the start point clear; only the last move's point (the destination)
        // and the release are covered.
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1", "drag2", "drag-to-end"], up: "up-at-end",
            releases: ["up-at-start", "up-after-1", "up-after-2"],
            target: target, currentObservation: { .focused(target) },
            observeAt: { $0 >= 2 ? .focused(cover) : .focused(target) },
            post: { posted.append($0) }, pause: { _ in }
        )) { XCTAssertEqual($0 as? SyntheticMouseClickDelivery.FenceFailure, .recipientChanged(expected: target, actual: cover, deliveredPresses: 1)) }
        XCTAssertEqual(posted, ["move", "down", "drag1", "drag2", "up-after-2"], "nothing was dropped on the covering window")
    }

    private struct PromptOpened: Error {}

    func testADragLetsGoWhenAPromptOpensBeforeTheRelease() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        var posted: [String] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1", "drag2"], up: "up-at-end", releases: ["up-at-start", "up-after-1"],
            target: target, currentObservation: { .focused(target) },
            checkPrompt: { if posted.contains("drag2") { throw PromptOpened() } },
            post: { posted.append($0) }, pause: { _ in }
        )) { XCTAssertTrue($0 is PromptOpened) }
        XCTAssertEqual(posted, ["move", "down", "drag1", "drag2", "up-at-end"], "released once, where the pointer was")
    }

    private struct CannotMake: Error {}

    func testABackgroundDragThatCannotMakeAnEventSendsNothingAndAStoppedOneReleasesOnce() throws {
        let start = CGPoint(x: 0, y: 0), end = CGPoint(x: 100, y: 0)
        var posted: [DragSequence.Step] = []
        var stopped = false
        let stop = { (done: Int) throws in if stopped { throw StepwiseInput.Cancelled(completedSteps: done, totalSteps: DragSequence.moveCount) } }
        // Making the second move fails: nothing is sent, the button never goes down.
        var made = 0
        XCTAssertThrowsError(try DragSequence.run(from: start, to: end, pressPauseMicroseconds: 0, stillCurrent: { _ in true }, stop: stop, make: { step in
            if case .dragged = step { made += 1; if made == 2 { throw CannotMake() } }
            return step
        }, post: { posted.append($0) }, pause: { _ in })) { XCTAssertTrue($0 is CannotMake) }
        XCTAssertEqual(posted, [], "the button went down for a drag that could not be completed")
        // A Stop after the first move: exactly one release, where the pointer is.
        XCTAssertThrowsError(try DragSequence.run(from: start, to: end, pressPauseMicroseconds: 0, stillCurrent: { _ in true }, stop: stop, make: { $0 }, post: { step in
            posted.append(step)
            if case .dragged = step { stopped = true }
        }, pause: { _ in })) { XCTAssertEqual($0 as? StepwiseInput.Cancelled, StepwiseInput.Cancelled(completedSteps: 1, totalSteps: 10)) }
        XCTAssertEqual(posted, [.down(start), .dragged(CGPoint(x: 10, y: 0)), .up(CGPoint(x: 10, y: 0))])
        // A Stop before the press: nothing at all.
        posted = []
        XCTAssertThrowsError(try DragSequence.run(from: start, to: end, pressPauseMicroseconds: 0, stillCurrent: { _ in true }, stop: stop, make: { $0 },
                                                  post: { posted.append($0) }, pause: { _ in }))
        XCTAssertEqual(posted, [])
        // Unstopped: one release, at the destination.
        stopped = false
        let finish = try DragSequence.run(from: start, to: end, pressPauseMicroseconds: 0, stillCurrent: { _ in true }, stop: stop, make: { $0 },
                                          post: { posted.append($0) }, pause: { _ in })
        XCTAssertEqual(finish, .atDestination)
        XCTAssertEqual(posted.first, .down(start))
        XCTAssertEqual(posted.last, .up(end))
        XCTAssertEqual(posted.filter { if case .up = $0 { return true } else { return false } }.count, 1)
    }

    func testADragStoppedBeforeItsPressSendsNothing() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        var posted: [String] = []
        XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1"], up: "up", releases: ["release"], isStopped: { true },
            target: target, currentObservation: { .focused(target) }, post: { posted.append($0) }, pause: { _ in }
        ))
        XCTAssertEqual(posted, [], "no press, so no release that would turn it into a click")
    }

    private struct DragPrompt: Error {}

    func testAPromptThatAppearsBeforeTheDragPressSendsNoPress() {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        // The recipient stays valid throughout; a prompt is on screen before the pointer moves, or opens after it.
        for promptAfterMove in [false, true] {
            var posted: [String] = []
            XCTAssertThrowsError(try SyntheticMouseClickDelivery.deliverDrag(
                move: "move", down: "down", dragged: ["drag1"], up: "up", releases: ["release"],
                target: target, currentObservation: { .focused(target) },
                checkPrompt: { if !promptAfterMove || posted.contains("move") { throw DragPrompt() } },
                post: { posted.append($0) }, pause: { _ in }
            )) { XCTAssertTrue($0 is DragPrompt) }
            XCTAssertEqual(posted, promptAfterMove ? ["move"] : [], "the button was pressed with a prompt on screen")
        }
    }

    private struct SlowApp: Error {}

    func testAStopWhileTheAppListsItsActionsLeavesTheActionUnsent() throws {
        let path = try control(#"{"stopped":false,"stopGeneration":0}"#)
        let stop = StopSwitch(path: path, generation: 0)
        var pressed = false
        // The person presses Stop while the target app is answering which actions the element has.
        XCTAssertThrowsError(try CheckedAction.perform(supported: {
            try #"{"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8)
            return true
        }, checkpoint: {
            if stop.isStopped() { throw StepwiseInput.Cancelled(completedSteps: 0, totalSteps: 1) }
        }) { pressed = true; return true }) { XCTAssertTrue($0 is StepwiseInput.Cancelled) }
        XCTAssertFalse(pressed, "AXPress was performed after the Stop")
        // Unsupported: no checkpoint, no action; supported and running: the action.
        var checked = false
        XCTAssertFalse(try CheckedAction.perform(supported: { false }, checkpoint: { checked = true }) { pressed = true; return true })
        XCTAssertFalse(checked || pressed)
        XCTAssertTrue(try CheckedAction.perform(supported: { true }, checkpoint: {}) { true })
    }

    func testAStopWhileTheAppListsItsScrollActionsSendsNoFurtherPage() throws {
        // AX page scrolls as the helper runs them: the switch before each page, and again in `performAction`'s
        // checkpoint, after the app answered which actions the element has.
        let path = try control(#"{"stopped":false,"stopGeneration":0}"#)
        let stop = StopSwitch(path: path, generation: 0)
        var scrolled = 0
        XCTAssertThrowsError(try StepwiseInput.run(count: 3, isStopped: stop.isStopped) { page in
            _ = try CheckedAction.perform(supported: {
                // The person presses Stop while the app answers the second page's lookup.
                if page == 1 { try #"{"stopped":true,"stopGeneration":1}"#.write(toFile: path, atomically: true, encoding: .utf8) }
                return true
            }, checkpoint: {
                if stop.isStopped() { throw StepwiseInput.Cancelled(completedSteps: page, totalSteps: 3) }
            }) { scrolled += 1; return true }
        }) { XCTAssertEqual($0 as? StepwiseInput.Cancelled, StepwiseInput.Cancelled(completedSteps: 1, totalSteps: 3)) }
        XCTAssertEqual(scrolled, 1, "a page scrolled after the Stop")
    }

    func testAnUnstoppedDragIsUnchanged() throws {
        let target = SyntheticMouseClickDelivery.Recipient(ownerPID: 7, windowID: 9)
        var posted: [String] = []
        try SyntheticMouseClickDelivery.deliverDrag(
            move: "move", down: "down", dragged: ["drag1", "drag2"], up: "up",
            target: target, currentObservation: { .focused(target) }, post: { posted.append($0) }, pause: { _ in }
        )
        XCTAssertEqual(posted, ["move", "down", "drag1", "drag2", "up"])
    }
}

final class FollowUpTests: XCTestCase {
    func testAPointOnADisplayAboveTheMainOneIsOnThatDisplay() {
        // Two screens, as NSScreen lists them (display IDs), and their Quartz bounds as CGDisplayBounds gives them:
        // the main display, and a taller one stacked above it (y grows downward from the main display's top). Their
        // AppKit frames would be (0, 0, 1440, 900) and (0, 900, 1920, 1080).
        let screens: [UInt32?] = [1, 2]
        let quartz: [UInt32: CGRect] = [1: CGRect(x: 0, y: 0, width: 1440, height: 900), 2: CGRect(x: 0, y: -1080, width: 1920, height: 1080)]
        let index = { (frame: CGRect) in ScreenshotGeometry.screenIndex(for: frame, screens: screens) { quartz[$0]! } }
        XCTAssertEqual(index(CGRect(x: 100, y: -500, width: 1, height: 1)), 1, "a point on the upper display")
        XCTAssertEqual(index(CGRect(x: 100, y: 800, width: 1, height: 1)), 0)
        // With AppKit frames, this point (below the main display's bottom edge in Quartz) was put on the upper one.
        XCTAssertNil(index(CGRect(x: 100, y: 950, width: 1, height: 1)))
        // A window mostly on the upper display that reaches a few points onto the main one is on the upper one.
        XCTAssertEqual(index(CGRect(x: 100, y: -600, width: 800, height: 610)), 1)
        // A screen whose display ID is unknown matches nothing.
        XCTAssertNil(ScreenshotGeometry.screenIndex(for: CGRect(x: 1, y: 1, width: 1, height: 1), screens: [nil]) { _ in .infinite })
    }

    private struct HitTestFailed: Error {}
    private struct Stale: Error {}

    func testAHitTestThatFailsBecauseTheTargetClosedAnswersStaleCapture() {
        // The stacking check passed; the target window closed before the hit test answered.
        var windowOpen = true
        XCTAssertThrowsError(try CaptureTargetLoss.afterCheckPassed(captureStillCurrent: { windowOpen }, stale: { Stale() }) { () throws -> Int in
            windowOpen = false
            throw HitTestFailed()
        }) { XCTAssertTrue($0 is Stale, "the caller was told to retry in the foreground instead of observing again") }
        // The capture still matches: the hit test's own error stands. Without a capture, too.
        XCTAssertThrowsError(try CaptureTargetLoss.afterCheckPassed(captureStillCurrent: { true }, stale: { Stale() }) { () throws -> Int in throw HitTestFailed() }) {
            XCTAssertTrue($0 is HitTestFailed)
        }
        XCTAssertThrowsError(try CaptureTargetLoss.afterCheckPassed(captureStillCurrent: nil, stale: { Stale() }) { () throws -> Int in throw HitTestFailed() }) {
            XCTAssertTrue($0 is HitTestFailed)
        }
        XCTAssertEqual(try CaptureTargetLoss.afterCheckPassed(captureStillCurrent: { false }, stale: { Stale() }) { 7 }, 7, "a hit test that worked is not rechecked")
    }

    private struct NotFocused: Error {}

    func testAnAppSwitchDuringTheFocusedFieldReadStopsTheKeys() {
        // The person switches apps while the helper reads the focused field's metadata.
        var targetFocused = true
        var steps: [String] = []
        XCTAssertThrowsError(try ForegroundKeyCheck.run(
            windowFocused: { steps.append("window"); if !targetFocused { throw NotFocused() } },
            noPrompt: { steps.append("prompt") },
            field: { steps.append("field"); targetFocused = false }
        )) { XCTAssertTrue($0 is NotFocused) }
        XCTAssertEqual(steps, ["window", "prompt", "field", "window"])
        // Focus moves to a password field in the same window while the window is checked again: the window check
        // passes, the field check refuses.
        var focusedField = "username"
        var cleared: String?
        XCTAssertThrowsError(try ForegroundKeyCheck.run(
            windowFocused: { if cleared != nil { focusedField = "password" } },
            noPrompt: {},
            field: { cleared = focusedField },
            sameField: { if focusedField != cleared { throw NotFocused() } }
        )) { XCTAssertTrue($0 is NotFocused, "the key went to the password field") }
        // The person switches apps while that last field read is in flight (the old app still reports the same
        // field): the front-app check, which reads no Accessibility, refuses.
        var frontApp = "target"
        XCTAssertThrowsError(try ForegroundKeyCheck.run(
            windowFocused: {}, noPrompt: {}, field: {},
            sameField: { frontApp = "other" },
            appInFront: { if frontApp != "target" { throw NotFocused() } }
        )) { XCTAssertTrue($0 is NotFocused, "the key went to the app the person switched to") }
        // Pairs are posted only after the whole check passes.
        targetFocused = true
        var posted: [String] = []
        var readsLeft = 1
        XCTAssertThrowsError(try KeyPairDelivery.deliver(["a-down", "a-up", "b-down", "b-up"], isStopped: { false }, checkRecipient: {
            try ForegroundKeyCheck.run(windowFocused: { if !targetFocused { throw NotFocused() } }, noPrompt: {}, field: {
                if readsLeft == 0 { targetFocused = false }
                readsLeft -= 1
            })
        }) { posted.append($0) })
        XCTAssertEqual(posted, ["a-down", "a-up"], "the second character reached the app the person switched to")
    }
}

final class TypingPauseTests: XCTestCase {
    func testAnActionAimedAtTheAppThePersonTypesInWaits() {
        let now = 1_000.0
        // The person pressed a key 0.4 s ago in the app in front, which is the target.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: 0.4, own: nil, now: now), .personTyping(secondsSinceKey: 0.4))
        // An action aimed at another app is not in their way.
        XCTAssertEqual(TypingPause.decide(targetPid: 8, frontmostPid: 7, secondsSinceKey: 0.4, own: nil, now: now), .proceed)
        // They stopped typing a while ago.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: 3.5, own: nil, now: now), .proceed)
        // The last key was the helper's own (foreground typing posted at the HID tap until 999.7).
        let own = TypingPause.OwnKeys(from: 998.0, until: 999.7)
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: 0.4, own: own, now: now), .proceed)
        // A key after the helper's own is the person's.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: 0.1, own: own, now: now), .personTyping(secondsSinceKey: 0.1))
        // So is one 50 ms after the helper's last post: it is not hidden for the rest of the window.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: 0.25, own: own, now: now), .personTyping(secondsSinceKey: 0.25))
        // An unreadable input clock, with the target in front: wait rather than assume.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: 7, secondsSinceKey: nil, own: nil, now: now), .personTyping(secondsSinceKey: nil))
        // Nothing known in front: the keys go nowhere the action aims at.
        XCTAssertEqual(TypingPause.decide(targetPid: 7, frontmostPid: nil, secondsSinceKey: 0.1, own: nil, now: now), .proceed)
    }
}
