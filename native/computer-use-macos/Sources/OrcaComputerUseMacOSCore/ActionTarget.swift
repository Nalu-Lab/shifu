import Foundation

/// How an action's target is named for the person (the action record's summary, the agent cursor). Text-entry
/// elements are named by role only: their title can be what was typed.
public enum ActionTarget {
    public static let textEntryRoles: Set<String> = ["AXTextField", "AXTextArea", "AXSecureTextField", "AXComboBox", "AXSearchField"]

    /// An element whose role could not be read is not named either: it may be a text field whose title is its text.
    public static func name(role: String?, subrole: String?, title: String?, label: String?) -> String? {
        guard let role, !textEntryRoles.contains(role) else { return nil }
        if SecureInputPolicy.isSecure(role: role, subrole: subrole) { return nil }
        for candidate in [title, label] {
            guard let text = candidate?.replacingOccurrences(of: "\n", with: " ").trimmingCharacters(in: .whitespacesAndNewlines),
                  !text.isEmpty else { continue }
            return text.count > 60 ? String(text.prefix(60)) + "…" : text
        }
        return nil
    }
}
