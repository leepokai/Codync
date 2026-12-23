import CodyncKit
import SwiftUI

/// A conversation in a chat or a thread of the bot `owner`: who it is with, how it stands and what it is held to, then
/// what it was about; never what was said. A tap opens it, at the card of what it settled on. One that settled with no
/// conversation to open shows that card under it.
struct ConversationCapsuleRow: View {
    let owner: String
    /// A run of messages that lead to one conversation, oldest first; never empty.
    let entries: [Entry]
    let open: (PushedChat) -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.rowWillToggle) private var rowWillToggle
    /// Its card is open under it.
    @State private var shown = false

    var body: some View {
        let conversation = entries.last?.conversationId.flatMap { model.bots[$0] }
        let capsule = ConversationCapsule(entries, conversation: conversation)
        let inPlace = conversation == nil ? capsule.conclusion : nil
        VStack(alignment: .leading, spacing: Space.s10) {
            Button { tap(capsule, conversation) } label: { label(capsule, conversation) }
                .buttonStyle(PressScale())
                .disabled(conversation == nil && inPlace == nil)
                .accessibilityElement(children: .combine)
                .accessibilityHint(L10n.tr(inPlace == nil ? "Open conversation" : shown ? "Show less" : "Show more"))
            if shown, let inPlace {
                ConclusionCardView(card: ConclusionCard(inPlace, failed: capsule.failed))
                    .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // On the left edge and at the step of the requests' lines around it.
        .padding(.top, Space.s6)
        .padding(.bottom, Space.s2)
    }

    private func tap(_ capsule: ConversationCapsule, _ conversation: Bot?) {
        if conversation != nil || !shown {
            Analytics.shared.capture(.conversationOpened(found: conversation != nil, concluded: capsule.conclusion != nil))
        }
        if let conversation {
            open(PushedChat(id: conversation.id, anchor: capsule.anchor))
        } else {
            rowWillToggle()
            Motion.animate { shown.toggle() }
        }
    }

    /// Too long for its line, what it was about gives way first, then the name; the rest is never cut.
    private func label(_ capsule: ConversationCapsule, _ conversation: Bot?) -> some View {
        let quiet = capsule.failed ? Palette.danger : Palette.secondary
        return HStack(spacing: Space.s6) {
            if capsule.failed { Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger) }
            if let conversation, let other = ConversationCapsule.otherSide(entries, in: conversation, owner: owner) {
                PartyMark(bot: conversation.sideBot(other))
            }
            if let lead = capsule.lead { Text(L10n.fill(L10n.tr(lead), ["count": String(capsule.count)])).foregroundStyle(quiet).layoutPriority(2) }
            Text(capsule.name).fontWeight(.semibold).foregroundStyle(capsule.failed ? Palette.danger : Palette.text).layoutPriority(1)
            if let place = capsule.place { Text(L10n.fill(L10n.tr("on {computer}"), ["computer": place])).layoutPriority(2) }
            if let app = capsule.app { Text(verbatim: "· \(app)").layoutPriority(2) }
            if let topic = capsule.topic { shrinkingAway(topic) }
            HStack(spacing: Space.s6) {
                if capsule.working {
                    ThinkingOrb(size: 13, color: Palette.secondary).accessibilityElement().accessibilityLabel(L10n.tr("Working"))
                } else if let state = capsule.state {
                    Text(verbatim: "· \(L10n.tr(state))").foregroundStyle(capsule.attention ? Palette.attention : quiet)
                }
                if capsule.attention { ThinkingOrb(state: .listening, size: 14, color: Palette.warning).accessibilityHidden(true) }
                if let level = capsule.level { HeldLevelMark(level: level) }
                if conversation != nil {
                    chevron("chevron.right")
                } else if capsule.conclusion != nil {
                    chevron("chevron.down").rotationEffect(.degrees(shown ? 180 : 0))
                }
            }
            .layoutPriority(2)
        }
        .lineLimit(1)
        .font(.footnote)
        .foregroundStyle(Palette.secondary)
        .padding(.horizontal, Space.s10)
        .padding(.vertical, Space.s6)
        .background(Palette.field, in: .capsule)
        .contentShape(.capsule)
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
        Image(systemName: name).font(.caption2).foregroundStyle(Palette.tertiary)
    }
}

/// The mark of a bot or one of its threads as a side: always the bot's avatar, so a thread shows whose it is; nothing for
/// one that isn't on this computer.
struct PartyMark: View {
    let bot: String
    @Environment(BotStore.self) private var model

    var body: some View {
        if let bot = model.bots[bot] { CharacterAvatar(bot: bot, size: 18, animated: false).accessibilityHidden(true) }
    }
}

/// Both sides of a conversation on one line, each under its bot's avatar. They get the same room, and what a short name
/// leaves goes to the other.
struct ConversationTitle: View {
    let sides: [ConversationSide]

    var body: some View {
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
            Image(systemName: level.symbol).font(.caption2)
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
