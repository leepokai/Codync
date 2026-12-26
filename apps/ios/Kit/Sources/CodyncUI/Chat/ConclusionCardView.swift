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
                whose.font(.footnote).foregroundStyle(Palette.secondary)
            }
            if conclusion.foldable == true { MessageFold(expanded: $expanded) { words } } else { words }
        }
        .conclusionCard()
    }

    /// One text, which wraps like one.
    private var whose: Text {
        let to = Text(verbatim: "→ \(conclusion.to)")
        guard let level = HeldLevel(rawValue: conclusion.level) else { return to }
        return Text("\(to)  \(Image(systemName: level.symbol)) \(L10n.tr(level.label))")
    }

    private var words: some View { MarkdownText(conclusion.text).equatable().textSelection(.enabled) }
}

extension View {
    /// The card that words handed on stand on.
    func conclusionCard() -> some View {
        frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.s16)
            .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
    }
}
