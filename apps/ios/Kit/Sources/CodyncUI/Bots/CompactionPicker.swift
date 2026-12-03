import CodyncKit
import SwiftUI

/// When the bot's chat is summarized: by the agent (auto), or by Codync early, near the limit or at a size its window holds.
struct CompactionPicker: View {
    /// Where it sits: a settings row with its explanation, or a control at the bottom right of the model panel's card,
    /// beside the permissions (`ModeMenu`).
    enum Placement { case settingsRow, panel }

    @Binding var selection: CompactionThreshold
    /// Nil until the agent has told its window.
    let range: TokenRange?
    /// The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown beside Auto.
    let own: Int?
    var placement = Placement.settingsRow
    @State private var typing = false
    @State private var typed = ""

    private static let presets: [(CompactionThreshold, String)] =
        [(.off, "Auto (default)"), (.early, "Early"), (.nearLimit, "Near the limit")]

    var body: some View {
        Group {
            switch placement {
            case .panel: chip
            case .settingsRow:
                ValueRow("Summarize long chats",
                         detail: "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner.") { menu }
            }
        }
        .codyncDialog("Custom size", isPresented: $typing, message: "Thousands of tokens, rounded to 10K, up to what the model holds.",
                      field: DialogField(range.map { "\($0.min / 1000)–\($0.max / 1000)" } ?? "", text: $typed, keyboard: .numbersAndPunctuation)) {
            let tokens = TokenRange.typed(typed)
            return [DialogAction("Save", enabled: tokens != nil) {
                if let range, let tokens { selection = .tokens(range.fit(tokens)) }
            }]
        }
    }

    private var menu: some View {
        DropdownMenu { items } label: {
            HStack(spacing: 6) {
                Text(verbatim: label).lineLimit(1)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.secondary)
            }
            .foregroundStyle(Palette.text)
            .outlinedPill()
        }
    }

    /// The model panel's, as `ModeMenu`'s.
    private var chip: some View {
        DropdownMenu { items } label: {
            PanelChipLabel(icon: "arrow.down.right.and.arrow.up.left", value: label)
        }
        .accessibilityLabel(L10n.tr("Summarize long chats"))
        .accessibilityValue(label)
        .help(L10n.tr("Summarize long chats"))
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

    private var label: String {
        if case .tokens(let tokens) = selection { return Self.size(tokens) }
        if selection == .off, let own { return "\(L10n.tr("Default")) · \(Self.size(own))" }
        return L10n.tr((Self.presets.first { $0.0 == selection } ?? Self.presets[0]).1)
    }

    /// "120K".
    static func size(_ tokens: Int) -> String { "\(tokens / 1000)K" }
}
