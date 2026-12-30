import CodyncKit
import SwiftUI

/// One round of a conversation, or work handed out, in a chat or a thread of the bot `owner`: who it is with, what it is
/// about, how it stands and what it is held to; never what was said. A tap opens its page at that round. One with no page
/// to open shows what came of it under it.
struct ConversationCapsuleRow: View {
    let owner: String
    let link: ConversationLink
    /// The entry of its page it opens at.
    let anchor: String?
    let open: (PushedChat) -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.rowWillToggle) private var rowWillToggle
    @Environment(\.dynamicTypeSize) private var typeSize
    /// What came of it is open under it.
    @State private var shown = false

    var body: some View {
        let page = link.id.flatMap(model.bot)
        let inPlace = page == nil ? link.words : nil
        VStack(spacing: Space.s10) {
            Button { tap(page) } label: { label(ConversationCapsule(link, page: page), opensPage: page != nil, unfolds: inPlace != nil) }
                .buttonStyle(PressScale())
                .disabled(page == nil && inPlace == nil)
                .accessibilityElement(children: .combine)
                .accessibilityHint(page == nil && inPlace == nil ? "" : L10n.tr(inPlace == nil ? "Open conversation" : shown ? "Show less" : "Show more"))
            if shown, let inPlace {
                MarkdownText(inPlace).equatable().copyActions(inPlace)
                    .conclusionCard()
                    .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity)
        // Center the whole record, including the status and chevron.
        .padding(.top, Space.s6)
        .padding(.bottom, Space.s2)
    }

    private func tap(_ page: Bot?) {
        if page != nil || !shown {
            Analytics.shared.capture(.conversationOpened(found: page != nil, concluded: link.brought == true))
        }
        if let page {
            open(PushedChat(id: page.id, anchor: anchor))
        } else {
            rowWillToggle()
            Motion.animate { shown.toggle() }
        }
    }

    /// Too long for its line, what it is about gives way first, then the name; the rest is never cut: in the largest text
    /// sizes how it stands has a line of its own.
    private func label(_ capsule: ConversationCapsule, opensPage: Bool, unfolds: Bool) -> some View {
        let stacked = typeSize.isAccessibilitySize
        let lines = stacked ? AnyLayout(VStackLayout(spacing: Space.s2)) : AnyLayout(HStackLayout(spacing: Space.s6))
        return lines {
            HStack(spacing: Space.s6) { who(capsule) }.lineLimit(1)
            HStack(spacing: Space.s6) {
                if let state = capsule.state {
                    Text(verbatim: stacked ? L10n.tr(state) : "· \(L10n.tr(state))")
                        .foregroundStyle(capsule.attention ? Palette.attention : capsule.failed ? Palette.danger : Palette.secondary)
                }
                if capsule.waiting { ThinkingOrb(size: 13, color: Palette.secondary).accessibilityHidden(true) }
                if capsule.attention { ThinkingOrb(state: .listening, size: 14, color: Palette.warning).accessibilityHidden(true) }
                if let level = capsule.level { HeldLevelMark(level: level) }
                if opensPage {
                    chevron("chevron.right")
                } else if unfolds {
                    chevron("chevron.down").rotationEffect(.degrees(shown ? 180 : 0))
                }
            }
            .layoutPriority(1)
        }
        .font(.footnote)
        .foregroundStyle(Palette.secondary)
        .padding(.horizontal, stacked ? Space.s16 : Space.s10)
        .padding(.vertical, Space.s6)
        .background(Palette.field, in: shape)
        .contentShape(shape)
    }

    private var shape: AnyShape {
        typeSize.isAccessibilitySize ? AnyShape(RoundedRectangle(cornerRadius: Radius.l, style: .continuous)) : AnyShape(.capsule)
    }

    /// Who it is with and what it is about.
    @ViewBuilder private func who(_ capsule: ConversationCapsule) -> some View {
        if capsule.failed {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger).accessibilityHidden(true)
        }
        if link.group == true, let page = link.id.flatMap({ model.bot($0) }) {
            GroupAvatar(members: model.members(of: page), size: 18, animated: false).accessibilityHidden(true)
        }
        switch link.mark(owner: owner, botName: { model.bot($0)?.name }) {
        case .thread: Image(systemName: "text.bubble").accessibilityHidden(true)
        case .bot(let id): PartyMark(bot: id)
        case nil: EmptyView()
        }
        if capsule.several.isEmpty {
            Text(capsule.name).fontWeight(.semibold).foregroundStyle(capsule.failed ? Palette.danger : Palette.text).layoutPriority(1)
        } else {
            ForEach(capsule.several) { AskedMark(one: $0, named: capsule.several.count < 3) }.layoutPriority(1)
            if let count = capsule.count { Text(verbatim: "+\(capsule.more) · \(count)").monospacedDigit().layoutPriority(2) }
        }
        if let place = capsule.place { Text(L10n.fill(L10n.tr("on {computer}"), ["computer": place])).layoutPriority(2) }
        if let app = capsule.app { Text(verbatim: "· \(app)").layoutPriority(2) }
        if let topic = capsule.topic { shrinkingAway(topic) }
    }

    /// Cut short, but gone rather than cut to the dot before it: a text alone never gets narrower than that.
    private func shrinkingAway(_ topic: String) -> some View {
        let words = Text(verbatim: "· \(topic)").foregroundStyle(Palette.text)
        return ViewThatFits(in: .horizontal) {
            words
            words.frame(minWidth: 0, idealWidth: 30, maxWidth: .infinity, alignment: .leading)
            Color.clear.frame(width: 0, height: 0).accessibilityElement().accessibilityLabel(topic)
        }
    }

    private func chevron(_ name: String) -> some View {
        Image(systemName: name).font(.caption2).foregroundStyle(Palette.tertiary).accessibilityHidden(true)
    }
}

/// One of several a capsule leads to: its mark, its name where there is room for all of them, and how it stands.
private struct AskedMark: View {
    let one: Asked
    let named: Bool
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(spacing: Space.s4) {
            if let bot = one.bot { PartyMark(bot: bot) }
            // One without a mark goes by its name.
            if named || one.bot.flatMap({ model.bot($0) }) == nil { Text(one.name).fontWeight(.semibold).foregroundStyle(Palette.text) }
            if let state = one.stands { AnswerMark(state: state) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([one.name, one.stands.map { L10n.tr($0.label) }].compactMap(\.self).joined(separator: ", "))
    }
}

/// How the answer of one of several stands, beside its name; nothing for one that the user stopped.
struct AnswerMark: View {
    let state: RoundState

    var body: some View {
        Group {
            switch state {
            case .waiting: ThinkingOrb(size: 13, color: Palette.secondary)
            case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger)
            case .passed: Image(systemName: "minus.circle").foregroundStyle(Palette.tertiary)
            case .stopped: EmptyView()
            case .answered, .done: Image(systemName: "checkmark").foregroundStyle(Palette.secondary)
            }
        }
        .font(.caption2.weight(.semibold))
        .accessibilityElement()
        .accessibilityLabel(L10n.tr(state.label))
    }
}

/// Rounds in a row that are over and brought nothing here: one line, which opens to their capsules.
struct MoreRounds: View {
    let owner: String
    let entries: [Entry]
    let open: (PushedChat) -> Void

    var body: some View {
        let count = entries.count
        FoldLine(label: count == 1 ? L10n.tr("1 more round") : L10n.fill(L10n.tr("{count} more rounds"), ["count": "\(count)"]),
                 opened: .conversationUnfolded(.talks, count: count),
                 expandedLabel: count == 1 ? L10n.tr("Collapse 1 round") : L10n.fill(L10n.tr("Collapse {count} rounds"), ["count": "\(count)"])) {
            ForEach(entries) { entry in
                if let link = entry.conversationLink {
                    ConversationCapsuleRow(owner: owner, link: link, anchor: entry.data.conversationAnchor, open: open)
                }
            }
        }
    }
}

/// The mark of a bot or one of its threads as a side: always the bot's avatar, so a thread shows whose it is; nothing for
/// one that isn't on this computer.
struct PartyMark: View {
    let bot: String
    @Environment(BotStore.self) private var model

    var body: some View {
        if let bot = model.side(bot) { CharacterAvatar(bot: bot, size: 18, animated: false).accessibilityHidden(true) }
    }
}

/// Both sides of a conversation on one line, each under its bot's avatar. They get the same room, and what a short name
/// leaves goes to the other. More of them: their avatars, each over the edge of the one before, and their names.
struct ConversationTitle: View {
    let talk: Bot

    private var sides: [Party] { talk.sides }

    var body: some View {
        if sides.count > 2 { group } else { pair }
    }

    private var group: some View {
        HStack(spacing: Space.s6) {
            HStack(spacing: -Space.s6) {
                ForEach(sides.enumerated().filter { at, side in sides.firstIndex { $0.bot == side.bot } == at }, id: \.offset) { _, side in
                    if let bot = side.bot { PartyMark(bot: bot) }
                }
            }
            Text(talk.talkName).lineLimit(1)
        }
        .accessibilityElement(children: .combine)
    }

    private var pair: some View {
        HStack(spacing: Space.s6) {
            ForEach(sides.indices, id: \.self) { index in
                let side = sides[index]
                if index > 0 { Text(verbatim: "⇄").foregroundStyle(Palette.tertiary).layoutPriority(1) }
                HStack(spacing: Space.s6) {
                    // Both of one bot: its avatar is there already.
                    if let bot = side.bot, index == 0 || bot != sides[0].bot { PartyMark(bot: bot) }
                    Text(side.name)
                }
            }
        }
        .lineLimit(1)
        .accessibilityElement(children: .combine)
    }
}

/// A level as a symbol and one word, in quiet ink.
struct HeldLevelMark: View {
    let level: HeldLevel

    var body: some View {
        HStack(spacing: Space.s4) {
            Image(systemName: level.symbol).font(.caption2).accessibilityHidden(true)
            Text(L10n.tr(level.label)).fontWeight(.medium)
        }
        .foregroundStyle(Palette.secondary)
    }
}

/// Under the box in a conversation held below Allow: what the user types there is held too. `home`: to the bot's own
/// chat, which never is.
struct ConversationHeldCaption: View {
    let conversation: Bot?
    var home: (() -> Void)?

    var body: some View {
        if let level = conversation?.conversation?.level.flatMap(HeldLevel.init) {
            HStack(spacing: Space.s4) {
                Text(level.fill("You type at {level} here too"))
                    .foregroundStyle(Palette.tertiary)
                if let home {
                    Button(action: home) { Text("· \(L10n.tr("Private chat")) ›").foregroundStyle(Palette.secondary).contentShape(.rect) }
                        .buttonStyle(PressScale())
                        .accessibilityLabel(L10n.tr("Private chat"))
                }
            }
            .font(.caption)
            .padding(.bottom, Space.s4)
        }
    }
}
