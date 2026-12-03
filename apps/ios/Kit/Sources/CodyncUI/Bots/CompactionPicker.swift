import CodyncKit
import SwiftUI

/// When the bot's chat is summarized: by the agent (auto), or by Codync early, near the limit or at a size its window
/// holds. Its one place is the middle of a model panel's bottom row (`PanelMenus`), as its short value; the name, the
/// full choice and what it does are its accessibility label, value and hint.
struct CompactionPicker: View {
    @Binding var selection: CompactionThreshold
    /// Nil until the agent has told its window.
    let range: TokenRange?
    /// The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown beside Auto.
    let own: Int?
    @State private var typing = false
    @State private var typed = ""

    private static let presets: [(CompactionThreshold, String)] =
        [(.off, "Auto (default)"), (.early, "Early"), (.nearLimit, "Near the limit")]

    var body: some View {
        DropdownMenu { items } label: {
            PanelChipLabel(icon: "arrow.down.right.and.arrow.up.left", value: value)
        }
        .accessibilityLabel(L10n.tr("Summarize long chats"))
        .accessibilityValue(label)
        .accessibilityHint(L10n.tr(Self.explanation))
        .help(Text(verbatim: "\(L10n.tr("Summarize long chats")): \(label)\n\(L10n.tr(Self.explanation))"))
        .codyncDialog("Custom size", isPresented: $typing, message: "Thousands of tokens, rounded to 10K, up to what the model holds.",
                      field: DialogField(range.map { "\($0.min / 1000)–\($0.max / 1000)" } ?? "", text: $typed, keyboard: .numbersAndPunctuation)) {
            let tokens = TokenRange.typed(typed)
            return [DialogAction("Save", enabled: tokens != nil) {
                if let range, let tokens { selection = .tokens(range.fit(tokens)) }
            }]
        }
    }

    private var items: [MenuItem] {
        let rows = Self.presets.map { choice, title in MenuItem(title, selected: selection == choice) { selection = choice } }
        guard let range else {
            return rows + [MenuItem("Sizes show after the bot's next reply", divider: true, enabled: false) {}]
        }
        let picks = range.presets.map { tokens in
            MenuItem(Self.size(tokens), selected: selection == .tokens(tokens), verbatim: true) { selection = .tokens(tokens) }
        }
        var own = false
        if case .tokens(let tokens) = selection { own = !range.presets.contains(tokens) }
        let custom = MenuItem("Custom size…", selected: own, divider: !picks.isEmpty) {
            if case .tokens(let tokens) = selection { typed = "\(tokens / 1000)" } else { typed = "" }
            typing = true
        }
        return rows + [MenuItem("Set a size", divider: true, submenu: picks + [custom])]
    }

    /// What the choices do.
    private static let explanation = "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner."

    /// The button's short value: a size, Auto as the size the agent compacts at by the user's settings (else "Auto"),
    /// another preset's name.
    private var value: String {
        switch selection {
        case .tokens(let tokens): Self.size(tokens)
        case .off: own.map(Self.size) ?? L10n.tr("Auto")
        default: label
        }
    }

    /// The full choice, as its menu names it ("Default · 400K" for Auto with the agent's own size).
    private var label: String {
        if case .tokens(let tokens) = selection { return Self.size(tokens) }
        if selection == .off, let own { return "\(L10n.tr("Default")) · \(Self.size(own))" }
        return L10n.tr((Self.presets.first { $0.0 == selection } ?? Self.presets[0]).1)
    }

    /// "120K".
    static func size(_ tokens: Int) -> String { "\(tokens / 1000)K" }
}
