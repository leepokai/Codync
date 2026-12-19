import CodyncKit
import SwiftUI

/// When the bot's chat is summarized: by the agent (auto), or by Codync early, near the limit or at a size its window
/// holds. Its one place is the middle of a model panel's bottom row (`PanelMenus`), as its short value; its menu opens
/// with the name and what the choices do, which are also its accessibility label and hint (the full choice its value).
/// Below the choices, the bot's cache switches (`CacheSwitch`), where `settings` can change them: alone, with no
/// choices, where Codync doesn't summarize the chat but the agent keeps its cache warm.
struct CompactionPicker: View {
    /// Nil where Codync doesn't summarize this chat: only the cache switches show.
    var selection: Binding<CompactionThreshold>?
    /// Nil until the agent has told its window.
    let range: TokenRange?
    /// The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown beside Auto.
    let own: Int?
    /// The bot's settings, for its cache switches, and the saved bot that says which it has.
    var settings: Binding<BotDraft>?
    var bot: Bot?
    /// The bot's agent's name, which *Compact while idle* says it runs the own command of.
    var agent = ""
    @State private var typing = false
    @State private var typed = ""

    var body: some View {
        DropdownMenu { items } label: {
            PanelChipLabel(icon: "arrow.down.right.and.arrow.up.left", value: Self.shown(chosen.value(own: own)))
        }
        .accessibilityLabel(L10n.tr("Summarize long chats"))
        .accessibilityValue(label)
        .accessibilityHint(hint)
        .help(Text(verbatim: "\(L10n.tr("Summarize long chats")): \(label)" + (hint.isEmpty ? "" : "\n\(hint)")))
        .textPrompt("Custom size", isPresented: $typing, message: "Thousands of tokens, rounded to 10K, up to what the model holds.",
                      field: DialogField(range.map { "\($0.min / 1000)–\($0.max / 1000)" } ?? "", text: $typed, keyboard: .numbersAndPunctuation)) {
            let tokens = TokenRange.typed(typed)
            return [DialogAction("Save", enabled: tokens != nil) {
                if let range, let tokens { selection?.wrappedValue = .tokens(range.fit(tokens)) }
            }]
        }
    }

    /// The choice in use; Auto where Codync doesn't summarize (the agent does, on its own).
    private var chosen: CompactionThreshold { selection?.wrappedValue ?? .off }

    /// The bot's cache switches, each a row that turns it on or off; one the agent's config decides can't be picked.
    private var switches: [MenuItem] {
        guard let settings, let bot else { return [] }
        return settings.wrappedValue.cacheSwitches(of: bot).enumerated().map { index, row in
            MenuItem(row.title, selected: row.on, divider: index == 0, detail: row.detail(agent: agent),
                     enabled: !row.fromAgent) {
                settings.wrappedValue.set(row.kind, !row.on)
            }
        }
    }

    private var items: [MenuItem] {
        guard let selection else {
            return [MenuItem("Summarize long chats", enabled: false) {}] + switches
        }
        return choices(selection) + switches
    }

    /// The setting's name and what its choices do above them (nothing else on a phone says it), then the choices.
    private func choices(_ selection: Binding<CompactionThreshold>) -> [MenuItem] {
        let header = MenuItem("Summarize long chats", detail: L10n.tr(Self.explanation), enabled: false) {}
        let rows = [header] + CompactionThreshold.presets.enumerated().map { index, preset in
            MenuItem(preset.1, selected: selection.wrappedValue == preset.0, divider: index == 0) { selection.wrappedValue = preset.0 }
        }
        guard let range else {
            return rows + [MenuItem("Sizes show after the bot's next reply", divider: true, enabled: false) {}]
        }
        let picks = range.presets.map { tokens in
            MenuItem(CompactionThreshold.size(tokens), selected: selection.wrappedValue == .tokens(tokens), verbatim: true) {
                selection.wrappedValue = .tokens(tokens)
            }
        }
        var own = false
        if case .tokens(let tokens) = selection.wrappedValue { own = !range.presets.contains(tokens) }
        let custom = MenuItem("Custom size…", selected: own, divider: !picks.isEmpty) {
            if case .tokens(let tokens) = selection.wrappedValue { typed = "\(tokens / 1000)" } else { typed = "" }
            typing = true
        }
        return rows + [MenuItem("Set a size", divider: true, submenu: picks + [custom])]
    }

    /// What the choices do.
    private static let explanation = "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner."

    /// What the choices do; nothing where there are none (only the cache switches).
    private var hint: String { selection == nil ? "" : L10n.tr(Self.explanation) }

    /// The full choice, as its menu names it.
    private var label: String { Self.shown(chosen.label(own: own)) }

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
