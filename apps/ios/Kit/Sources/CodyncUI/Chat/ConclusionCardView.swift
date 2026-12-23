import CodyncKit
import SwiftUI

extension EnvironmentValues {
    /// The message a capsule led to, whose conclusion shows whole.
    @Entry var ledTo: String?
}

/// What each exchange came to stays on the message it ended with, close under it and apart from the next one.
struct RoundReports: View {
    let entry: Entry
    @Environment(\.ledTo) private var ledTo

    var body: some View {
        ForEach(ConclusionCard.cards(entry.data.reports ?? [], above: entry.data.text)) { card in
            ConclusionCardView(card: card, unfolded: ledTo == entry.id)
                .padding(.top, Space.s6)
                .padding(.bottom, Space.s14)
        }
    }
}

/// The card of one exchange: what it was about, whose conclusion it is, held below Allow whose words they are too, then its
/// words.
struct ConclusionCardView: View {
    let card: ConclusionCard
    /// Shown whole, however long.
    var unfolded = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s16) {
            ForEach(card.parts) { part in
                let first = part.id == card.parts.first?.id
                VStack(alignment: .leading, spacing: Space.s10) {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        if first { title }
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: Space.s8) { line(part, failed: first && card.failed) }
                            VStack(alignment: .leading, spacing: Space.s2) { line(part, failed: first && card.failed) }
                        }
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                    }
                    if !part.same { ConclusionText(report: part.report, unfolded: unfolded) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.s16)
        .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
    }

    private var title: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s8) {
            Image(systemName: card.failed ? "exclamationmark.triangle.fill" : "checkmark.circle")
                .fontWeight(.regular)
                .foregroundStyle(card.failed ? Palette.danger : Palette.text)
                .accessibilityHidden(true)
            Text(card.topic ?? L10n.tr("Conclusion"))
        }
        .font(.headline)
        .foregroundStyle(Palette.text)
        .accessibilityAddTraits(.isHeader)
    }

    /// Whose conclusion it is, and that its words are the message's.
    @ViewBuilder private func line(_ part: ConclusionCard.Part, failed: Bool) -> some View {
        if let whose = whose(part, failed: failed) { whose }
        if part.same { Text(verbatim: "↑ \(L10n.tr("Same as the message above"))") }
    }

    /// Whose conclusion it is, and held below Allow whose words they are and at what level: one text, which wraps like one.
    private func whose(_ part: ConclusionCard.Part, failed: Bool) -> Text? {
        let report = part.report
        var pieces: [Text] = []
        if failed { pieces.append(Text(L10n.tr("Failed")).foregroundStyle(Palette.danger)) }
        if let to = report.to {
            // A title that is the topic leaves this line to say it is the conclusion.
            let whose = report.delivery == "history" ? "\(to) · \(L10n.tr("History only"))" : "\(card.topic == nil ? "" : "\(L10n.tr("Conclusion")) ")→ \(to)"
            pieces.append(Text(verbatim: part.topic.map { "\(whose) · \($0)" } ?? whose))
        }
        if let level = part.level {
            let words = report.from.map { L10n.fill(L10n.tr("From {name}, at {level}"), ["name": $0, "level": L10n.tr(level.label)]) }
            pieces.append(Text("\(Image(systemName: level.symbol)) \(words ?? L10n.tr(level.label))"))
        }
        return pieces.first.map { pieces.dropFirst().reduce($0) { Text("\($0)  \($1)") } }
    }
}

/// A conclusion's words, as a message's; a long one folds.
private struct ConclusionText: View {
    let report: RoundReport
    let unfolded: Bool
    /// What the reader made of it since.
    @State private var expanded: Bool?

    var body: some View {
        if report.foldable == true {
            MessageFold(expanded: Binding { expanded ?? unfolded } set: { expanded = $0 }) { words }
        } else {
            words
        }
    }

    private var words: some View { MarkdownText(report.text).equatable().copyActions(report.text) }
}
