import CodyncKit
import SwiftUI

/// The host owns selection and expiry; a tap only requests an answer and waits for its streamed state.
/// The last row sends the user's own words as an ordinary message, which the host takes as the answer. An answer that
/// waits for the running turn to end says so here (`answerWaits`), and a tap on an option is in no queue: `sendNow` hands
/// it over.
struct DecisionCard: View {
    let entry: Entry
    var answering: String?
    let respond: (String) -> Void
    let reply: (String) -> Void
    let sendNow: () -> Void
    @State private var expanded = false
    @State private var shownHeight: CGFloat = 0
    @State private var fullHeight: CGFloat = 0

    private var d: EntryData { entry.data }
    private var pending: Bool { d.decisionStatus == .pending }
    /// The clamped question hides lines: only then is there something to expand.
    private var clamped: Bool { fullHeight > shownHeight + 1 }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            HStack(alignment: .top, spacing: Space.s8) {
                Text(d.decisionQuestion())
                    .font(.headline).foregroundStyle(Palette.text)
                    .lineLimit(expanded ? nil : 4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { shownHeight = $0 }
                    .background(alignment: .top) {
                        Text(d.decisionQuestion()).font(.headline).fixedSize(horizontal: false, vertical: true).hidden()
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fullHeight = $0 }
                    }
                    .copyActions(d.question ?? "")
                if expanded || clamped {
                    IconButton(expanded ? "Collapse" : "Expand", systemImage: expanded ? "chevron.up" : "chevron.down") {
                        Motion.animate { expanded.toggle() }
                    }
                    .accessibilityIdentifier("decision-expand")
                }
            }
            if pending {
                VStack(spacing: Space.s2) {
                    ForEach(Array((d.choices ?? []).enumerated()), id: \.offset) { index, choice in
                        option(choice, index: index)
                    }
                    // Typing in the chat doesn't answer a thread's card, nor one only an option answers.
                    if d.takesOwnWords {
                        OwnAnswer(reply: reply)
                            .disabled(answering != nil).opacity(answering == nil ? 1 : 0.4)
                    }
                }
                .padding(.horizontal, -Space.s8)
            } else {
                settled
            }
            WorkThreadLine(data: d)
        }
        .askingCard()
        .accessibilityElement(children: .contain).accessibilityIdentifier("decision-card")
    }

    /// What was picked, and under it that the agent has yet to read it.
    private var settled: some View {
        HStack(spacing: Space.s8) {
            VStack(alignment: .leading, spacing: Space.s4) {
                Text(d.decisionOutcome)
                    .font(.caption.weight(.medium)).foregroundStyle(Palette.secondary)
                    .accessibilityIdentifier("decision-outcome")
                if d.answerWaits != nil {
                    Text(L10n.tr("The bot reads it once this turn ends"))
                        .font(.caption).foregroundStyle(Palette.tertiary)
                        .accessibilityIdentifier("decision-waits")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if d.answerWaits != nil {
                IconButton("Send now", systemImage: "arrow.turn.down.right", action: sendNow)
                    .disabled(answering != nil)
                    .accessibilityIdentifier("decision-send-now")
            }
        }
    }

    private func option(_ choice: String, index: Int) -> some View {
        Button { respond(choice) } label: {
            HStack(spacing: Space.s10) {
                RowNumber {
                    if answering == choice { Spinner(size: 12) } else { Text(verbatim: "\(index + 1)") }
                }
                WordsRow(spacing: Space.s10) {
                    Text(d.decisionChoice(choice)).font(.body.weight(d.recommended == index ? .semibold : .regular))
                        .foregroundStyle(Palette.text).multilineTextAlignment(.leading)
                } beside: {
                    if d.recommended == index {
                        Text(L10n.tr("Suggested")).font(.caption).foregroundStyle(Palette.tertiary)
                    }
                }
            }
            .decisionRow()
        }
        .buttonStyle(RowStyle()).disabled(answering != nil)
        .opacity(answering == nil || answering == choice ? 1 : 0.4)
        .accessibilityIdentifier("decision-option-\(index)")
    }
}

/// The last row: the user's own answer, sent with Return or the send button. A pencil marks it, not a number:
/// a typed number only ever picks an option.
private struct OwnAnswer: View {
    let reply: (String) -> Void
    @State private var text = ""
    @FocusState private var typing: Bool

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        HStack(spacing: Space.s10) {
            RowNumber { Image(systemName: "pencil") }
            TextField(L10n.tr("Something else"), text: $text,
                      prompt: Text(L10n.tr("Something else")).foregroundStyle(Palette.tertiary))
                .font(.body).foregroundStyle(Palette.text)
                .focused($typing).submitLabel(.send).onSubmit(send)
                .accessibilityIdentifier("decision-own")
            if !trimmed.isEmpty {
                IconButton("Send", systemImage: "arrow.up", action: send)
                    .accessibilityIdentifier("decision-own-send")
            }
        }
        .decisionRow()
        .background(typing ? Palette.field : .clear, in: RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
        .animation(Motion.hover, value: typing)
        .onTapGesture { typing = true }
    }

    private func send() {
        guard !trimmed.isEmpty else { return }
        reply(trimmed)
        text = ""
        typing = false
    }
}

/// A row's number, or the own answer's pencil. VoiceOver reads the row itself. The approval card's rows have it too.
struct RowNumber<Content: View>: View {
    @ViewBuilder let content: Content
    @ScaledMetric(relativeTo: .caption) private var side: CGFloat = 24

    var body: some View {
        content
            .font(.caption.weight(.semibold).monospacedDigit()).foregroundStyle(Palette.secondary)
            .frame(width: side, height: side)
            .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// An option row lights up while pressed.
struct RowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? Palette.fieldStrong : .clear,
                        in: RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
            .animation(Motion.press, value: configuration.isPressed)
    }
}

/// The form of a card that asks: a choice, an approval, another computer's request.
private struct AskingCard: ViewModifier {
    /// The widest it gets, on an iPad: it grows with the text, so a line holds as many words at every text size.
    @ScaledMetric private var width: CGFloat = 560

    func body(content: Content) -> some View {
        content
            .padding(Space.s16).frame(maxWidth: width, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
            .padding(.trailing, Space.s40)
    }
}

extension View {
    func askingCard() -> some View { modifier(AskingCard()) }

    func decisionRow() -> some View {
        frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.horizontal, Space.s8).padding(.vertical, Space.s4).contentShape(Rectangle())
    }
}
