import CodyncKit
import SwiftUI

/// When the bot's chat is summarized: by the agent (auto), or by Codync early, near the limit or at a size its window holds.
struct CompactionPicker: View {
    @Binding var selection: CompactionThreshold
    /// Nil until the agent has told its window.
    let range: TokenRange?
    /// Custom size…: the form asks for it (`compactionSizeDialog`), from outside its list, where a list row's dialog
    /// keeps the actions it opened with and its Save never enables.
    let askSize: () -> Void

    private static let presets: [(CompactionThreshold, String)] =
        [(.off, "Auto (default)"), (.early, "Early"), (.nearLimit, "Near the limit")]

    var body: some View {
        ValueRow("Summarize long chats",
                 detail: "Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner.") {
            DropdownMenu { items } label: {
                HStack(spacing: 6) {
                    Text(verbatim: label).lineLimit(1)
                    Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.secondary)
                }
                .foregroundStyle(Palette.text)
                .outlinedPill()
            }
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
        let custom = MenuItem("Custom size…", selected: own, divider: !picks.isEmpty, action: askSize)
        return rows + [MenuItem("Set a size", divider: true, submenu: picks + [custom])]
    }

    private var label: String {
        if case .tokens(let tokens) = selection { return Self.size(tokens) }
        return L10n.tr((Self.presets.first { $0.0 == selection } ?? Self.presets[0]).1)
    }

    /// "120K".
    static func size(_ tokens: Int) -> String { "\(tokens / 1000)K" }
}

extension View {
    /// The Custom size dialog of a `CompactionPicker`, opening with the size picked now.
    func compactionSizeDialog(isPresented: Binding<Bool>, selection: Binding<CompactionThreshold>, range: TokenRange?) -> some View {
        modifier(CompactionSizeDialog(isPresented: isPresented, selection: selection, range: range))
    }
}

private struct CompactionSizeDialog: ViewModifier {
    @Binding var isPresented: Bool
    @Binding var selection: CompactionThreshold
    let range: TokenRange?
    @State private var typed = ""

    func body(content: Content) -> some View {
        content
            .codyncDialog("Custom size", isPresented: $isPresented, message: "Thousands of tokens, rounded to 10K, up to what the model holds.",
                          field: DialogField(range.map { "\($0.min / 1000)–\($0.max / 1000)" } ?? "", text: $typed, keyboard: .numbersAndPunctuation)) {
                let tokens = TokenRange.typed(typed)
                return [DialogAction("Save", enabled: tokens != nil) {
                    if let range, let tokens { selection = .tokens(range.fit(tokens)) }
                }]
            }
            .onChange(of: isPresented) { _, shown in
                guard shown else { return }
                if case .tokens(let tokens) = selection { typed = "\(tokens / 1000)" } else { typed = "" }
            }
    }
}
