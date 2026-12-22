import CodyncKit
import SwiftUI

/// A conversation in a chat or a thread of the bot `owner`: who it is with, the level held there and how it stands,
/// never what was said. A tap opens it. What it settled on goes under it.
struct ConversationCapsuleRow: View {
    let owner: String
    /// A run of messages that lead to one conversation, oldest first; never empty.
    let entries: [Entry]
    var open: ((String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        let id = entries.last?.conversationId
        let conversation = id.flatMap { model.bots[$0] }
        let capsule = ConversationCapsule(entries, conversation: conversation)
        VStack(spacing: 6) {
            Button { if let id { open?(id) } } label: { label(capsule, conversation) }
                .buttonStyle(PressScale())
                .disabled(conversation == nil || open == nil)
                .accessibilityElement(children: .combine)
                .accessibilityHint(L10n.tr("Open conversation"))
            if let conclusion = capsule.conclusion {
                Text(conclusion.text)
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
                if let level = ConversationLevel(rawValue: conclusion.level), level != .allow {
                    Text(L10n.fill(L10n.tr("From {name}, at {level}"), ["name": conclusion.from, "level": L10n.tr(level.label)]))
                        .font(.caption)
                        .foregroundStyle(Palette.tertiary)
                }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 6)
    }

    private func label(_ capsule: ConversationCapsule, _ conversation: Bot?) -> some View {
        let quiet = capsule.failed ? Palette.danger : Palette.secondary
        return HStack(spacing: 6) {
            if capsule.failed { Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger) }
            if let conversation, let other = ConversationCapsule.otherSide(entries, in: conversation, owner: owner) {
                ConversationSide(id: other, conversation: conversation)
            }
            Text(L10n.fill(L10n.tr(capsule.lead), ["count": String(capsule.count)])).foregroundStyle(quiet)
            Text(capsule.name).fontWeight(.semibold).foregroundStyle(capsule.failed ? Palette.danger : Palette.text)
            if let place = capsule.place { Text(L10n.fill(L10n.tr("on {computer}"), ["computer": place])) }
            // Never cut off: the name gives way to what follows it.
            HStack(spacing: 6) {
                if let app = capsule.app { Text("· \(app)") }
                if capsule.working {
                    ThinkingOrb(size: 13, color: Palette.secondary).accessibilityElement().accessibilityLabel(L10n.tr("Working"))
                } else if let state = capsule.state {
                    Text("· \(L10n.tr(state))").foregroundStyle(capsule.attention ? Palette.attention : quiet)
                }
                if capsule.attention { ThinkingOrb(state: .listening, size: 14, color: Palette.warning).accessibilityHidden(true) }
                if let level = capsule.level { ConversationLevelMark(level: level) }
                if conversation != nil { Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary) }
            }
            .layoutPriority(1)
        }
        .lineLimit(1)
        .font(.footnote)
        .foregroundStyle(Palette.secondary)
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(Palette.field, in: .capsule)
        .contentShape(.capsule)
    }
}

/// The face of a side: a bot's avatar, a thread's mark, nothing for one that isn't on this computer.
struct ConversationSide: View {
    let id: String
    let conversation: Bot?
    @Environment(BotStore.self) private var model

    var body: some View {
        if let bot = model.bots[id] {
            CharacterAvatar(bot: bot, size: 18, animated: false)
        } else if conversation?.conversation?.threads?.contains(where: { $0.id == id }) == true {
            Image(systemName: "text.bubble")
        }
    }
}

/// A level as a symbol and one word, in quiet ink.
struct ConversationLevelMark: View {
    let level: ConversationLevel

    var body: some View {
        HStack(spacing: 3) {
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
        if let level = conversation?.conversation?.level.flatMap(ConversationLevel.init), level != .allow {
            HStack(spacing: 4) {
                Text(L10n.fill(L10n.tr("You type at {level} here too"), ["level": L10n.tr(level.label)]))
                    .foregroundStyle(Palette.tertiary)
                if let home {
                    Button(action: home) { Text("· \(L10n.tr("Private chat")) ›").foregroundStyle(Palette.secondary).contentShape(.rect) }
                        .buttonStyle(PressScale())
                        .accessibilityLabel(L10n.tr("Private chat"))
                }
            }
            .font(.caption)
            .padding(.bottom, 4)
        }
    }
}

struct RoundReports: View {
    let entry: Entry

    var body: some View {
        ForEach(entry.data.reports ?? [], id: \.self) { report in
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle")
                    Text(report.delivery == "history" ? "\(L10n.tr("Conclusion")) · \(report.to) · \(L10n.tr("History only"))" : "\(L10n.tr("Conclusion")) → \(report.to)").fontWeight(.semibold)
                    if let level = report.level.flatMap(ConversationLevel.init(rawValue:)) {
                        ConversationLevelMark(level: level).font(.footnote)
                    }
                }
                .font(.subheadline)
                if report.text.trimmingCharacters(in: .whitespacesAndNewlines) == entry.data.text?.trimmingCharacters(in: .whitespacesAndNewlines) {
                    Text("↑ \(L10n.tr("Same as the message above"))").font(.footnote).foregroundStyle(Palette.secondary)
                } else {
                    Text(report.text).textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Palette.field, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .padding(.vertical, 8)
        }
    }
}
