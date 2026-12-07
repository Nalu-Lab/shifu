import Foundation

/// Text never goes into a password field, whatever route would carry it: set-value, type-text into a chosen element
/// or into whatever has focus, paste-text, or a key that types a character. The decision is made on the element that
/// would receive the input.
public enum SecureInputPolicy {
    public static let code = "secure_field_protected"
    public static let message = "the element that would receive this input is a password field; agents never type, paste or set text there. Ask the person to enter it"

    public struct Refusal: Error, CustomStringConvertible, Equatable {
        public var description: String { SecureInputPolicy.message }
    }

    /// Text with no known recipient: Accessibility did not say which element has focus, so it could be a password
    /// field. Synthetic text, character keys and paste are refused; an indexed type-text or set-value names its field.
    public struct UnknownRecipient: Error, CustomStringConvertible, Equatable {
        public static let code = "recipient_unknown"
        public static let message = "Accessibility does not say which field has keyboard focus, so the text could reach a password field; nothing more was typed. Use type-text --element-index or set-value on the field instead"
        public var description: String { Self.message }
        public init() {}
    }

    /// A window or sheet that holds a password field is a sign-in or authentication form. Its other controls (the
    /// user name, the confirm button) are part of signing in, which is the person's: no control there takes input.
    public struct SignInRefusal: Error, CustomStringConvertible, Equatable {
        public static let code = "sign_in_protected"
        public static let message = "this window holds a password field (a sign-in or authentication form); agents do not type, click or scroll in it. Ask the person to sign in"
        public var description: String { Self.message }
        public init() {}
    }

    /// One attribute read: its string value (nil when the element has none) or a failure such as a timeout.
    public enum AttributeRead: Equatable { case value(String?), failed }

    /// What the check reads from the receiving element.
    public struct Field: Equatable {
        /// The field's metadata from `read`, given the role already read; nil when any read failed, since a field
        /// known secure only by a subrole that timed out must not pass as ordinary.
        /// As below, reading the role too; nil when it cannot be read.
        public static func read(_ read: (String) -> AttributeRead) -> Field? {
            guard case let .value(role?) = read("AXRole") else { return nil }
            return Field.read(role: role, read)
        }

        public static func read(role: String, _ read: (String) -> AttributeRead) -> Field? {
            var values: [String: String?] = [:]
            for attribute in ["AXSubrole", "AXTitle", "AXDescription", "AXPlaceholderValue", "AXPlaceholder"] {
                guard case let .value(value) = read(attribute) else { return nil }
                values[attribute] = value
            }
            return Field(role: role, subrole: values["AXSubrole"] ?? nil, title: values["AXTitle"] ?? nil, label: values["AXDescription"] ?? nil,
                         placeholder: (values["AXPlaceholderValue"] ?? nil) ?? (values["AXPlaceholder"] ?? nil))
        }

        public var role: String?
        public var subrole: String?
        public var title: String?
        public var label: String?
        public var placeholder: String?

        public init(role: String?, subrole: String? = nil, title: String? = nil, label: String? = nil, placeholder: String? = nil) {
            self.role = role
            self.subrole = subrole
            self.title = title
            self.label = label
            self.placeholder = placeholder
        }
    }

    /// The one classification of a sensitive field, for every route and for the snapshot's own redaction:
    /// NSSecureTextField's role, a web password input's subrole, or a text field whose role, subrole, title,
    /// description or placeholder says password, passcode, secure or a verification code.
    public static func isSecure(_ field: Field) -> Bool {
        if field.role == "AXSecureTextField" || field.subrole == "AXSecureTextField" { return true }
        guard let role = field.role, SnapshotRenderHeuristics.shouldProbeSecureTextMetadata(role: role) else { return false }
        let haystack = [role, field.subrole, field.title, field.label, field.placeholder].map { $0 ?? "" }.joined(separator: " ").lowercased()
        return ["secure", "password", "passcode", "verification code", "one-time code"].contains(where: haystack.contains)
    }

    public static func isSecure(role: String?, subrole: String?) -> Bool { isSecure(Field(role: role, subrole: subrole)) }

    /// Keys that move or confirm rather than type.
    private static let namedKeys: Set<String> = [
        "return", "enter", "tab", "backspace", "delete", "escape", "esc", "left", "right", "down", "up", "insert", "home",
        "pageup", "page_up", "forwarddelete", "end", "pagedown", "page_down",
    ]

    /// Whether a key or shortcut enters text: a character (or space) without Command/Control, or Command-V. A chord
    /// that does not parse counts as text (the helper refuses to send it anyway).
    public static func keyEntersText(_ spec: String) -> Bool {
        guard let chord = KeyChord.parse(spec) else { return true }
        let command = chord.modifiers.contains(where: KeyChord.commandModifiers.contains)
        if chord.key == "v" && command { return true }
        // Control-Y yanks the text a macOS text view last killed (Control-K) into the field.
        if chord.key == "y" && chord.modifiers.contains(where: ["ctrl", "control"].contains) { return true }
        if chord.key.count == 1 { return !command }
        return !namedKeys.contains(chord.key)
    }


    /// Whether `method` (with `key` for key presses) carries text into its target.
    public static func entersText(method: String, key: String?) -> Bool {
        switch method {
        case "setValue", "typeText", "pasteText": return true
        case "pressKey", "hotkey": return key.map(keyEntersText) ?? true
        default: return false
        }
    }

    /// Throws when text would go into a password field. `field` describes the receiving element.
    public static func validate(method: String, key: String?, field: Field) throws {
        if entersText(method: method, key: key), isSecure(field) { throw Refusal() }
    }

    public static func validate(method: String, key: String?, role: String?, subrole: String?) throws {
        try validate(method: method, key: key, field: Field(role: role, subrole: subrole))
    }

    /// As `validate`, for text whose receiver is looked up live: `recipient` nil (no focused element known, or one
    /// whose metadata could not be read) refuses text with `UnknownRecipient`. `others` are further candidates (the
    /// snapshot's focused element), refused the same way when unreadable.
    public static func validate(method: String, key: String?, recipient: Field?, others: [Field?] = []) throws {
        guard entersText(method: method, key: key) else { return }
        guard let recipient, !others.contains(where: { $0 == nil }) else { throw UnknownRecipient() }
        if isSecure(recipient) || others.compactMap({ $0 }).contains(where: isSecure) { throw Refusal() }
    }

    /// Whether an element of this role takes typed text. Labels (`AXStaticText` "Password requirements") are redacted
    /// like fields but do not make a window a sign-in form.
    public static func isEntry(role: String?) -> Bool { role.map(ActionTarget.textEntryRoles.contains) ?? false }

    /// Whether any of a window's elements (its sheets included) is a password entry field.
    public static func holdsSecureField(_ fields: [Field]) -> Bool { fields.contains { isEntry(role: $0.role) && isSecure($0) } }

    /// Refuses every input method in a window that holds a password field.
    public static func validateWindow(method: String, holdsSecureField: Bool) throws {
        if holdsSecureField, AppProtection.inputMethods.contains(method) { throw SignInRefusal() }
    }

    /// A window the check could not read to the end: it may hold a password field, so it takes no input either.
    public struct UncheckedWindow: Error, CustomStringConvertible, Equatable {
        public static let code = "window_unchecked"
        public static let message = "this window is too large (or too deep) to check fully for a password field, so agents do not give it input. Ask the person to do this step"
        public var description: String { Self.message }
        public init() {}
    }

    /// Refuses every input method unless the scan finished and found no password field.
    public static func validateWindow(method: String, scan: SecureFieldScan.Outcome) throws {
        guard AppProtection.inputMethods.contains(method) else { return }
        switch scan {
        case .clear: return
        case .secureField: throw SignInRefusal()
        case .incomplete: throw UncheckedWindow()
        }
    }
}


/// Looks for a password entry field in a window: its children and its attached sheets (`AXSheets`, which some apps
/// expose only there), down to every leaf. Running out of `budget` nodes or `maxDepth` levels before the end, or a
/// read that failed (`nil` from `children`, `sheets` or `field`, for example an app timing out), is `incomplete`,
/// never `clear`.
public enum SecureFieldScan {
    public enum Outcome: Equatable { case clear, secureField, incomplete }

    public static func scan<Node>(_ root: Node, children: (Node) -> [Node]?, sheets: (Node) -> [Node]?, field: (Node) -> SecureInputPolicy.Field?,
                                  budget: Int = 4000, maxDepth: Int = 64) -> Outcome {
        var stack: [(node: Node, depth: Int)] = [(root, 0)]
        var visited = 0
        while let (node, depth) = stack.popLast() {
            visited += 1
            if visited > budget { return .incomplete }
            guard let candidate = field(node) else { return .incomplete }
            if SecureInputPolicy.isEntry(role: candidate.role), SecureInputPolicy.isSecure(candidate) { return .secureField }
            guard let attached = sheets(node), let nested = children(node) else { return .incomplete }
            let next = attached + nested
            if next.isEmpty { continue }
            if depth + 1 >= maxDepth { return .incomplete }
            stack.append(contentsOf: next.reversed().map { ($0, depth + 1) })
        }
        return .clear
    }
}

/// A key spec as the helper sends it: `+`-separated modifiers and exactly one key, case and spaces ignored. Both the
/// key that is delivered and the password-field check come from this one parse.
public enum KeyChord {
    public static let commandModifiers: Set<String> = ["cmd", "command", "meta", "super", "win", "cmdorctrl", "commandorcontrol", "ctrl", "control"]
    public static let otherModifiers: Set<String> = ["alt", "option", "shift"]

    public struct Parsed: Equatable {
        public let modifiers: [String]
        public let key: String
    }

    /// Nil for an empty part or anything other than one non-modifier key.
    public static func parse(_ spec: String) -> Parsed? {
        let parts = spec.split(separator: "+", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
        guard !parts.contains(where: \.isEmpty) else { return nil }
        let isModifier = { (part: String) in commandModifiers.contains(part) || otherModifiers.contains(part) }
        let keys = parts.filter { !isModifier($0) }
        guard keys.count == 1, let key = keys.first else { return nil }
        return Parsed(modifiers: parts.filter(isModifier), key: key)
    }

    /// Command-A, parsed like every other chord: a malformed spec (`cmd+x+a`) is not select-all.
    public static func isSelectAll(_ spec: String) -> Bool {
        guard let chord = parse(spec), chord.key == "a" else { return false }
        return chord.modifiers.contains { ["cmd", "command", "meta", "cmdorctrl", "commandorcontrol"].contains($0) }
    }
}

/// Text typed as down/up pairs: before every pair, `isStopped` and `checkRecipient` (still the target window, still
/// not a password field). A Stop ends delivery with `StepwiseInput.Cancelled`; a failed check throws its error. No
/// key is left held, since pairs are posted whole.
/// The check before foreground keys: the target window is focused, no prompt is on screen, and the focused field is
/// not a password field (`field`, which reads Accessibility and can take a while). Then, last: the window again (a
/// person who switched apps during that read does not get the keys), and `sameField`, focus still on the element
/// `field` cleared (focus can move to a password field in the same window during the window check), and finally
/// `appInFront`, which reads no Accessibility: an app switch during the last field read cannot redirect the keys.
public enum ForegroundKeyCheck {
    public static func run(windowFocused: () throws -> Void, noPrompt: () throws -> Void, field: () throws -> Void,
                           sameField: () throws -> Void = {}, appInFront: () throws -> Void = {}) throws {
        try windowFocused()
        try noPrompt()
        try field()
        try windowFocused()
        try sameField()
        try appInFront()
    }
}

public enum KeyPairDelivery {
    public static func deliver<Event>(_ events: [Event], isStopped: () -> Bool, checkRecipient: () throws -> Void, post: (Event) -> Void) throws {
        try StepwiseInput.run(count: (events.count + 1) / 2, isStopped: isStopped) { pair in
            try checkRecipient()
            for event in events[(pair * 2)..<min(pair * 2 + 2, events.count)] { post(event) }
        }
    }
}
