import CodyncKit
import SwiftUI

/// When the bot's chat is summarized: by the agent (auto), or by Codync early, near the limit or at a size its window
/// holds. Its one place is the middle of a model panel's bottom row (`PanelMenus`), as its short value; its menu opens
/// with the name and what the choices do, which are also its accessibility label and hint (the full choice its value).
struct CompactionPicker: View {
    @Binding var selection: CompactionThreshold
    /// Nil until the agent has told its window.
    let range: TokenRange?
    /// The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown beside Auto.
    let own: Int?
    @State private var typing = false
    @State private var typed = ""

    var body: some View {
        DropdownMenu { items } label: {
            PanelChipLabel(icon: "arrow.down.right.and.arrow.up.left", value: Self.shown(selection.value(own: own)))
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
        // The setting's name and what its choices do, above them: nothing else on a phone says it.
        let header = MenuItem("Summarize long chats", detail: L10n.tr(Self.explanation), enabled: false) {}
        let rows = [header] + CompactionThreshold.presets.enumerated().map { index, preset in
            MenuItem(preset.1, selected: selection == preset.0, divider: index == 0) { selection = preset.0 }
        }
        guard let range else {
            return rows + [MenuItem("Sizes show after the bot's next reply", divider: true, enabled: false) {}]
        }
        let picks = range.presets.map { tokens in
            MenuItem(CompactionThreshold.size(tokens), selected: selection == .tokens(tokens), verbatim: true) { selection = .tokens(tokens) }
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
    private static let explanation = "Auto uses the agent's own summarization when it is verified; otherwise Codync protects the chat at Proactive. The other choices have Codync summarize sooner."

    /// The full choice, as its menu names it.
    private var label: String { Self.shown(selection.label(own: own)) }

    /// A `CompactionText` in the app's language.
    fileprivate static func shown(_ text: CompactionText) -> String {
        if text.verbatim { return text.title }
        return text.own.map { "\(L10n.tr(text.title)) · \($0)" } ?? L10n.tr(text.title)
    }
}

/// When the chat is summarized, shown, not chosen (`PanelMenus` while a fallback runs): `CompactionPicker`'s button.
struct CompactionValue: View {
    let selection: CompactionThreshold
    /// The size the agent compacts at by the user's settings, for Auto.
    let own: Int?

    var body: some View {
        let value = CompactionPicker.shown(selection.value(own: own))
        PanelChipLabel(icon: "arrow.down.right.and.arrow.up.left", value: value, chevron: false)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L10n.tr("Summarize long chats"))
            .accessibilityValue(value)
    }
}
