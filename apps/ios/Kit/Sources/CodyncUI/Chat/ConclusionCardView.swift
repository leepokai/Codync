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
                .padding(.top, 6)
                .padding(.bottom, 14)
        }
    }
}

/// The card of one exchange: what it was about, whose conclusion it is and at what level, then its words.
struct ConclusionCardView: View {
    let card: ConclusionCard
    /// Shown whole, however long.
    var unfolded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ForEach(card.parts) { part in
                let first = part.id == card.parts.first?.id
                VStack(alignment: .leading, spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        if first { title }
                        line(part, failed: first && card.failed)
                            .font(.footnote)
                            .foregroundStyle(Palette.secondary)
                    }
                    if !part.same { ConclusionText(report: part.report, unfolded: unfolded) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
        .background(Palette.field, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private var title: some View {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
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

    /// Whose conclusion it is and at what level, below Allow whose words they are: one text, which wraps like one.
    private func line(_ part: ConclusionCard.Part, failed: Bool) -> Text {
        let report = part.report
        var pieces: [Text] = []
        if failed { pieces.append(Text(L10n.tr("Failed")).foregroundStyle(Palette.danger)) }
        if let to = report.to {
            // A title that is the topic leaves this line to say it is the conclusion.
            let whose = report.delivery == "history" ? "\(to) · \(L10n.tr("History only"))" : "\(card.topic == nil ? "" : "\(L10n.tr("Conclusion")) ")→ \(to)"
            pieces.append(Text(verbatim: part.topic.map { "\(whose) · \($0)" } ?? whose))
        }
        if let level = part.level {
            let label = L10n.tr(level.label)
            let held = level == .allow ? nil : report.from.map { L10n.fill(L10n.tr("From {name}, at {level}"), ["name": $0, "level": label]) }
            pieces.append(Text("\(Image(systemName: level.symbol)) \(Text(held ?? label).fontWeight(held == nil ? .medium : .regular))"))
        }
        if part.same { pieces.append(Text(verbatim: "↑ \(L10n.tr("Same as the message above"))")) }
        return pieces.dropFirst().reduce(pieces.first ?? Text(verbatim: "")) { Text("\($0)  \($1)") }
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

    private var words: some View { MarkdownText(report.text).equatable().textSelection(.enabled) }
}
