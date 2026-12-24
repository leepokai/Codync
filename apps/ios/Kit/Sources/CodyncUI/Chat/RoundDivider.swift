import CodyncKit
import SwiftUI

/// Where a round of a conversation begins: what it is about, how it stands and what it is held to, between two
/// hairlines; under it the records it began with.
struct RoundDivider: View {
    let round: RoundInfo

    var body: some View {
        VStack(spacing: Space.s4) {
            HStack(spacing: Space.s12) {
                rule
                RoundWords(topic: round.topic, state: round.state, level: round.level, weight: .semibold).layoutPriority(1)
                rule
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            if !round.carries.isEmpty {
                FoldLine(label: carried, opened: .conversationUnfolded(.records, count: round.carries.count)) {
                    ForEach(round.carries, id: \.n) { record in
                        RoundWords(topic: record.topic, state: record.state).accessibilityElement(children: .combine)
                    }
                }
            }
        }
        .padding(.top, Space.s16)
        .padding(.bottom, Space.s4)
    }

    private var rule: some View {
        Rectangle().fill(Palette.border).frame(minWidth: Space.s16).frame(height: 1)
    }

    private var carried: String {
        let count = round.carries.count
        return count == 1 ? L10n.tr("Carries the last round's record")
            : L10n.fill(L10n.tr("Carries the last {count} rounds' records"), ["count": "\(count)"])
    }
}

/// What a round is about, then how it stands and what it is held to. Too long for their line, only the first is cut: in
/// the largest text sizes the rest has a line of its own.
private struct RoundWords: View {
    let topic: String?
    let state: String?
    var level: String?
    var weight: Font.Weight = .regular
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let lines = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: Space.s2)) : AnyLayout(HStackLayout(spacing: Space.s8))
        lines {
            if let topic { Text(topic).fontWeight(weight).foregroundStyle(Palette.text).lineLimit(1) }
            HStack(spacing: Space.s8) {
                if let state = state.flatMap(RoundState.init) {
                    Text(L10n.tr(state.label)).foregroundStyle(state == .failed ? Palette.danger : Palette.secondary)
                }
                if let level = level.flatMap(HeldLevel.init) { HeldLevelMark(level: level).fixedSize() }
            }
            .layoutPriority(1)
        }
        .font(.footnote)
    }
}
