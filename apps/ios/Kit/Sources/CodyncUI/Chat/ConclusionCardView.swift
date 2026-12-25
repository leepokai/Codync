import CodyncKit
import SwiftUI

/// What a side of a conversation handed on, where it did: whose chat or thread it went to, the level it is held to, then
/// its words.
struct ConclusionCardView: View {
    let conclusion: Conclusion
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            VStack(alignment: .leading, spacing: Space.s2) {
                HStack(alignment: .firstTextBaseline, spacing: Space.s8) {
                    Image(systemName: "checkmark.circle").fontWeight(.regular).accessibilityHidden(true)
                    Text(L10n.tr("Conclusion"))
                }
                .font(.headline)
                .foregroundStyle(Palette.text)
                .accessibilityAddTraits(.isHeader)
                whose?.font(.footnote).foregroundStyle(Palette.secondary)
            }
            if conclusion.foldable == true { MessageFold(expanded: $expanded) { words } } else { words }
        }
        .conclusionCard()
    }

    /// One text, which wraps like one.
    private var whose: Text? {
        let to = conclusion.to.map { Text(verbatim: "→ \($0)") }
        guard let level = HeldLevel(rawValue: conclusion.level) else { return to }
        let held = Text("\(Image(systemName: level.symbol)) \(L10n.tr(level.label))")
        return to.map { Text("\($0)  \(held)") } ?? held
    }

    private var words: some View { MarkdownText(conclusion.text).equatable().textSelection(.enabled) }
}

/// The conclusions a host before 2.66.0 keeps on the message its exchange ended with.
struct ConclusionsOn: View {
    let entry: Entry

    var body: some View {
        ForEach(Array(entry.data.conclusionsOn.enumerated()), id: \.offset) { ConclusionCardView(conclusion: $0.element) }
    }
}

extension View {
    /// The card that words handed on stand on.
    func conclusionCard() -> some View {
        frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.s16)
            .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
    }
}
