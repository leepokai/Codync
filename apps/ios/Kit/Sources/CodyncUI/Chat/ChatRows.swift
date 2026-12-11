import CodyncKit
import SwiftUI

/// The rows a conversation is made of.

/// One chat-visible entry in a chat, with what can be done to it.
struct ChatRow: View {
    let entry: Entry
    let groupStart: Bool
    /// The bot or group the chat belongs to.
    let chat: Bot?
    let openTrace: () -> Void
    /// Quotes this message in the composer; nil where it can't be.
    var reply: (() -> Void)?
    /// Opens the message's text for selecting a part to reply to; offered with `reply`, on a message that has text.
    /// Nil where the computer's host takes no part.
    var selectText: (() -> Void)?
    /// Asks to rewind the chat to this message of the user's; nil where it can't be (a group, an older computer).
    var rewind: (() -> Void)?
    /// A failure notice's "Add a fallback": the bot's details.
    var addFallback: (() -> Void)?
    /// An artifact card's artifact, full size.
    var openArtifact: ((ArtifactRef) -> Void)?
    /// A voice call's line: the call's conversation.
    var openCall: (() -> Void)?
    /// A tap on the message's quote: brings the quoted message (its id) into view.
    var openQuote: ((String) -> Void)?
    /// A `Planning · …` or `Working from plan · …` notice: its plan thread, by task id.
    var openPlanThread: ((String) -> Void)?
    /// A `Plan saved · v3 · …` row in a plan thread: that version of the plan.
    var openPlanVersion: ((Int) -> Void)?
    /// A group member's line about a task it started there: that member's thread.
    var openGroupTask: ((GroupTask) -> Void)?
    /// A bot-to-bot request's row: the conversation it opens, by id.
    var openConversation: ((String) -> Void)?
    @Environment(BotStore.self) private var model
    /// The thread this row shows in, whose cards a typed answer goes to; nil in a chat.
    @Environment(\.workThread) private var thread
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        switch entry.kind {
        case "user":
            VStack(alignment: .trailing, spacing: 4) {
                UserBubble(entry: entry, reply: reply, selectText: selectText, openQuote: openQuote, rewind: rewind)
                ReactionsRow(entry: entry)
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.botReactions)
            .padding(.top, groupStart ? 12 : 4)
        case "agent":
            VStack(alignment: .leading, spacing: 4) {
                if chat?.isGroup == true, groupStart { AuthorLabel(botId: entry.data.author) }
                AgentBubble(entry: entry, openTrace: openTrace, reply: reply, selectText: selectText, openArtifact: openArtifact, openQuote: openQuote,
                            openGroupTask: chat?.isGroup == true ? openGroupTask : nil)
                ReactionsRow(entry: entry)
                    .padding(.leading, chat?.isGroup == true ? 34 : 0)
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.botReactions)
            .padding(.top, groupStart ? 12 : 4)
        case "permission":
            VStack(alignment: .leading, spacing: 4) {
                if chat?.isGroup == true { AuthorLabel(botId: entry.data.author) }
                PermissionCard(entry: entry, hostName: model.hostName, answering: model.answering[entry.id]) { option in
                    model.respond(entry, option: option)
                }
            }
            .padding(.top, 12)
        default:
            if entry.kind == "notice", entry.data.decision == true {
                DecisionCard(entry: entry, answering: model.answering[entry.id]) { option in
                    model.decide(entry, option: option)
                } reply: { text in
                    // A card in a thread's own transcript (a plan thread's) is answered in that thread.
                    if let thread { model.send(text, to: thread) } else { model.send(text, to: entry.botId) }
                }
                .padding(.top, 12)
            } else if let request = entry.data.connectionRequest {
                ConnectionRequestCard(entry: entry, request: request).padding(.top, 12)
            } else if entry.data.newSession == true {
                SessionDivider(text: entry.data.text ?? "New session").padding(.top, 10)
            } else if let card = entry.data.handoff {
                HandoffCardRow(entry: entry, card: card).padding(.top, 10)
            } else if let link = entry.data.conversation {
                ConversationLinkRow(entry: entry, link: link, open: openConversation).padding(.top, 6)
            } else if let change = entry.data.agentSwitch {
                AgentSwitchRow(entry: entry, change: change).padding(.top, 10)
            } else if let resend = entry.data.resend, let line = resend.line() {
                ResendRow(entry: entry, resend: resend, line: line).padding(.top, 10)
            } else if let line = entry.data.modelFallback?.line() {
                Label(line, systemImage: "arrow.turn.down.right")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 10)
            } else if entry.data.continueChain == true {
                ContinueChainRow(entry: entry).padding(.top, 10)
            } else if entry.data.projectSettings != nil {
                ProjectSettingsOfferRow(entry: entry).padding(.top, 10)
            } else if let link = entry.data.planThread, !link.id.isEmpty, let openPlanThread {
                PlanNoticeRow(text: L10n.tr(entry.data.text ?? ""), icon: SlashCommands.plan.icon) { openPlanThread(link.id) }
                    .padding(.top, 10)
            } else if let doc = entry.data.planDoc, let openPlanVersion {
                PlanNoticeRow(text: L10n.tr(entry.data.text ?? ""), icon: "doc.text") { openPlanVersion(doc.version) }
                    .padding(.top, 10)
            } else if entry.data.call != nil, let openCall {
                CallLineRow(entry: entry, open: openCall).padding(.top, 6)
            } else {
                NoticeRow(entry: entry, addFallback: addFallback).padding(.top, 10)
            }
        }
    }
}

/// Where the user started a new session: the messages above it stay in sight, but the agent heard none of them.
struct SessionDivider: View {
    let text: String

    var body: some View {
        HStack(spacing: 10) {
            rule
            Text(L10n.tr(text)).font(.footnote).foregroundStyle(Palette.tertiary).fixedSize()
            rule
        }
        .accessibilityElement(children: .combine)
    }

    private var rule: some View {
        Rectangle().fill(Palette.border).frame(height: 1)
    }
}

/// A chat's time separator: Today 3:27 AM.
struct TimeSeparator: View {
    let date: Date

    var body: some View {
        Text(RelativeTime.separator(date))
            .font(.footnote)
            .foregroundStyle(Palette.tertiary)
            .frame(maxWidth: .infinity)
            .padding(.top, 18)
            .padding(.bottom, 6)
    }
}

/// Who wrote a message in a group: their avatar and name in their color.
struct AuthorLabel: View {
    let botId: String?
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = botId.flatMap { model.bots[$0] }
        HStack(spacing: 8) {
            if let bot { CharacterAvatar(bot: bot, size: 26, animated: false) }
            Text(model.authorName(botId))
                .font(.subheadline.weight(.medium))
                .foregroundStyle(bot.map { AvatarPalette.color($0.avatarColor) } ?? Palette.secondary)
        }
    }
}

/// The message a reply quotes, as its first line without Markdown markers. With `open`
/// (in a bubble), a tap brings the quoted message into view.
struct QuoteLine: View {
    let text: String
    var open: (() -> Void)?

    var body: some View {
        if let open {
            Button(action: open) { line }
                .buttonStyle(.plain)
                .accessibilityHint(L10n.tr("Show the quoted message"))
        } else {
            line
        }
    }

    private var line: some View {
        Label {
            Text(L10n.tr("“\(MessagePreview.text(text))”")).lineLimit(1)
        } icon: {
            Image(systemName: "text.bubble")
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Replying to \(text)")
    }
}

struct UserBubble: View {
    let entry: Entry
    var reply: (() -> Void)?
    var selectText: (() -> Void)?
    var openQuote: ((String) -> Void)?
    /// Rewind to here, in the long-press menu.
    var rewind: (() -> Void)?
    @Environment(BotStore.self) private var model
    /// The task's thread the message was written to: no reactions there, and Resend goes to the thread.
    @Environment(\.workThread) private var thread

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            if let attachments = entry.data.attachments, !attachments.isEmpty {
                AttachmentList(attachments: attachments, botId: entry.botId, menu: menu)
            }
            if !(entry.data.text ?? "").isEmpty || entry.data.replyTo != nil { text }
                status
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, 56)
    }

    private var text: some View {
            VStack(alignment: .leading, spacing: 4) {
                if let quote = entry.data.replyTo { QuoteLine(text: quote.text, open: openQuote.map { open in { open(quote.id) } }) }
                if let text = entry.data.text, !text.isEmpty {
                    let commands = SlashCommands.sent(entry, in: thread, model: model)
                    let marks = SlashCommands.capsuleWords(text, commands: commands,
                                                           later: entry.data.userWrote && SlashCommands.readsMidText(model.hostVersion?.version))
                    if text.hasPrefix("/"), let leading = SlashCommands.leading(text, commands: commands) {
                        let lead = text.count - leading.rest.count
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            CommandCapsule(command: leading.command, agentRegistry: model.agentRegistry)
                            if !leading.rest.isEmpty { words(leading.rest, marks: marks.dropFirst().map { ($0.lowerBound - lead)..<($0.upperBound - lead) }) }
                        }
                    } else {
                        words(text, marks: marks)
                    }
                }
            }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .contextActions(reactions: thread == nil ? menu.reactions : nil) { menu.textItems() }
                .task(id: entry.id) { reportUnresolved() }
    }

    /// A command with no bot to read it from shows as text: what this bubble once did in a thread. Counted once per
    /// message, so a later version shows whether it still happens.
    private func reportUnresolved() {
        guard entry.data.text?.hasPrefix("/") == true, model.bots[SlashCommands.botId(of: entry, in: thread)] == nil,
              Self.unresolvedReported.insert(entry.id).inserted else { return }
        Analytics.shared.capture(.commandBubbleUnresolved(thread == nil ? .chat : .thread))
    }

    /// The messages `commandBubbleUnresolved` went for this run: a lazy row's task runs again as it scrolls back into view.
    @MainActor private static var unresolvedReported: Set<String> = []

    /// The text, a skill it names later on (`marks`, character offsets) set off on the capsule's fill.
    private func words(_ text: String, marks: [Range<Int>] = []) -> some View {
        var styled = AttributedString(text)
        for mark in marks {
            let start = styled.characters.index(styled.startIndex, offsetBy: mark.lowerBound)
            let range = start..<styled.characters.index(start, offsetBy: mark.count)
            styled[range].backgroundColor = Palette.field
            styled[range].font = .body.weight(.medium)
        }
        return Text(styled)
            .font(.body)
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)
    }

    private var menu: MessageMenu {
        MessageMenu.of(entry, reactions: model.reactionPick(entry), reply: reply, selectText: selectText,
                       more: rewind.map { [MenuItem("Rewind to here", icon: "clock.arrow.circlepath", action: $0)] } ?? [])
    }

    @ViewBuilder private var status: some View {
        switch entry.data.status {
        case "sending":
            Text(L10n.tr("Sending…")).font(.caption2).foregroundStyle(Palette.tertiary)
        case "failed":
            HStack(spacing: 10) {
                Text(L10n.tr("Failed to send")).foregroundStyle(Palette.danger)
                Button(L10n.tr("Resend"), systemImage: "arrow.clockwise") { model.retry(entry, in: thread) }.labelStyle(.iconOnly).help("Resend")
                Button(L10n.tr("Delete"), systemImage: "trash") { model.discard(entry, in: thread) }.labelStyle(.iconOnly).help("Delete")
            }
            .buttonStyle(.plain)
            .font(.caption2.bold())
        case "cancelled":
            Text(L10n.tr("Not sent — stopped")).font(.caption2).foregroundStyle(Palette.tertiary)
        case "waiting", "held":
            HStack(spacing: 10) {
                Text(L10n.tr("Waiting for the computer to come online")).foregroundStyle(Palette.tertiary)
                Button(L10n.tr("Cancel"), systemImage: "xmark.circle") { model.cancelQueued(entry) }
                    .labelStyle(.iconOnly)
                    .help("Don't send")
                    .accessibilityLabel("Don't send")
            }
            .buttonStyle(.plain)
            .font(.caption2)
        case "delivering":
            Text(L10n.tr("Delivered to the computer")).font(.caption2).foregroundStyle(Palette.tertiary)
        default:
                EmptyView()
        }
    }
}

struct AgentBubble: View {
    let entry: Entry
    let openTrace: () -> Void
    var reply: (() -> Void)?
    var selectText: (() -> Void)?
    var openArtifact: ((ArtifactRef) -> Void)?
    var openQuote: ((String) -> Void)?
    var openGroupTask: ((GroupTask) -> Void)?
    @Environment(BotStore.self) private var model
    /// In a task's thread a message has Copy alone: reactions and "Show what it did" are the chat's.
    @Environment(\.workThread) private var thread

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // The message the bot answers (`reply_to`), above its bubble.
            if let quote = entry.data.replyTo { QuoteLine(text: quote.text, open: openQuote.map { open in { open(quote.id) } }).padding(.horizontal, 16) }
            if entry.data.artifact == nil, entry.data.voiceNoteFile == nil, let files = entry.data.files, !files.isEmpty {
                // Each card has the menu, its picture's copy items in Copy's place.
                ForEach(files) { file in FileDownloadCard(entry: entry, file: file, menu: menu) }
            } else {
                Group {
                    if let artifact = entry.data.artifact {
                        ArtifactCard(botId: entry.botId, ref: artifact) { openArtifact?(artifact) }
                    } else if let voiceNote = entry.data.voiceNoteFile {
                        VoiceNoteBubble(entry: entry, file: voiceNote)
                    } else if let openGroupTask, let link = entry.data.groupTask, let lines = link.lines() {
                        GroupTaskBubble(head: lines.head, summary: lines.summary) { openGroupTask(link) }
                    } else {
                        MarkdownText(entry.data.text ?? "").equatable()
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    }
                }
                .contextActions(reactions: thread == nil ? menu.reactions : nil) {
                    // A voice note's Download follows Copy and Select Text, as on Android.
                    menu.textItems(more: entry.data.voiceNoteFile.map { [downloadItem($0)] } ?? [])
                }
            }
            WorkThreadLine(data: entry.data).padding(.leading, 4)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 40)
    }

    /// A voice-note bubble's Download row: the player's own action, on the menu.
    private func downloadItem(_ file: SharedFile) -> MenuItem {
        let downloading = model.fileDownloads.isDownloading(file.id)
        return MenuItem(downloading ? "Cancel download" : "Download", icon: "arrow.down.to.line") {
            Motion.animate { model.fileDownloads.toggle(client: model.client, entryId: entry.id, botId: entry.botId, file: file) }
        }
    }

    private var menu: MessageMenu {
        MessageMenu.of(entry, reactions: model.reactionPick(entry), reply: reply, selectText: selectText,
                       more: thread == nil ? [MenuItem("Show what it did", icon: "list.bullet", action: openTrace)] : [])
    }
}

/// A member's line in a group about a task it started there (`GroupTask`): how the task stands, what it reported under
/// it, in the member's bubble; a tap opens its thread.
struct GroupTaskBubble: View {
    let head: String
    let summary: String?
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 4) {
                Label(head, systemImage: "checklist").foregroundStyle(Palette.text)
                if let summary { Text(summary).foregroundStyle(Palette.secondary) }
            }
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityHint(L10n.tr("Open thread"))
    }
}

struct NoticeRow: View {
    let entry: Entry
    var addFallback: (() -> Void)?

    var body: some View {
        let text = entry.data.text ?? ""
        // A call an older app logged, with no conversation to open.
        if let seconds = entry.data.callSeconds {
            Label(L10n.tr(text) + callLength(seconds), systemImage: "waveform")
                .font(.footnote.monospacedDigit())
                .foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity)
        } else {
            styled(text)
        }
    }

    @ViewBuilder private func styled(_ text: String) -> some View {
        switch entry.data.style {
        case "error":
            VStack(alignment: .leading, spacing: 10) {
                Label {
                    Text(L10n.tr(text)).font(.footnote).foregroundStyle(Palette.text).textSelection(.enabled)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger)
                }
                WorkThreadLine(data: entry.data)
                if entry.data.addFallback == true, let addFallback {
                    Button(L10n.tr("Add a fallback"), action: addFallback).buttonStyle(.secondary)
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.danger.opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
        default:
            Text(L10n.tr(text))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
        }
    }
}

/// A chain paused near its usage limit, with Continue to let it go on.
struct ContinueChainRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: 8) {
            Text(L10n.tr(entry.data.text ?? ""))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            if model.answering[entry.id] != nil {
                Spinner(size: 14)
            } else {
                Button(L10n.tr("Continue")) { model.continueChain(entry) }.buttonStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

/// The bot's current activity and elapsed time; with thinking details on (Settings), a tap unfolds the turn's steps.
struct WorkingIndicator: View {
    let bot: Bot
    let steps: [Entry]
    @AppStorage(ThinkingDetails.storageKey) private var details = false
    @State private var expanded = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var open: Bool { details && expanded }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            if details {
                Button {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { expanded.toggle() }
                } label: {
                    status.contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint(L10n.tr(open ? "Hide steps" : "Show steps"))
                .accessibilityValue(open ? "Expanded" : "Collapsed")
            } else {
                status
            }
            if open {
                WorkingSteps(steps: steps)
                    .padding(.top, 12)
                    .transition(.opacity)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(maxWidth: open ? .infinity : nil, alignment: .leading)
        .background(Palette.bubbleAgent, in: shape)
        // Folding steps never cross the pill's edge.
        .clipShape(shape)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 40)
    }

    private var status: some View {
        HStack(spacing: 8) {
            ThinkingOrb(state: bot.needsYou ? .listening : .working, size: 16, color: bot.needsYou ? Palette.warning : Palette.secondary)
            Text(L10n.tr(bot.activity.isEmpty ? "Working…" : bot.activity))
                .font(.subheadline)
                .foregroundStyle(bot.needsYou ? Palette.warning : Palette.secondary)
                .lineLimit(1)
                .frame(maxWidth: open ? .infinity : nil, alignment: .leading)
            if let started = bot.startedAt {
                Text(Date(milliseconds: started), style: .timer)
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(Palette.tertiary)
            }
            if details {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(open ? 90 : 0))
            }
        }
    }
}

/// This many of the current rows always overflow the cap even when every one is collapsed. Below it the box can
/// measure the exact height it hugs; at or past it the box is already at the cap, so the lazy list can use that
/// exact height instead of asking a lazy stack for an estimated ideal height.
private let lazyStepThreshold = 24

/// The turn's thinking, narration, tool calls and plan: hugs them, scrolls once they're taller than
/// 280 points, and keeps the newest in view. Long turns create only the steps in view; their unfolded state
/// lives outside the rows, which a lazy stack can drop while they are away. A turn can have none yet:
/// Claude's thinking text arrives as its thinking ends.
private struct WorkingSteps: View {
    let steps: [Entry]
    @State private var expansion = TraceExpansion()

    var body: some View {
        CappedHeight(max: 280) {
            ScrollView {
                if steps.count < lazyStepThreshold {
                    VStack(alignment: .leading, spacing: 10) { rows }
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    // Past the threshold the rows always overflow the cap; this floor keeps their lazy ideal height
                    // honest without measuring every row, so `CappedHeight` still caps the scroll view exactly.
                    LazyVStack(alignment: .leading, spacing: 10) { rows }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .frame(minHeight: 281, alignment: .top)
                }
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .defaultScrollAnchor(.bottom)
        }
    }

    @ViewBuilder private var rows: some View {
        if steps.isEmpty { Text(L10n.tr("Nothing yet.")).foregroundStyle(Palette.tertiary) }
        ForEach(Entry.nested(steps), id: \.entry.id) {
            TraceRow(entry: $0.entry, unfolded: true, expansion: expansion).nested($0.depth)
        }
    }
}

extension BotStore {
    /// The quick-reaction row for a message.
    func reactionPick(_ entry: Entry) -> ReactionPick {
        ReactionPick(emoji: Self.quickReactions, chosen: entry.data.reactions ?? []) { self.react(entry, $0) }
    }
}

/// A message's reactions: the user's (tapping one takes it back), then the bots', each emoji with
/// the avatars of the bots that chose it.
struct ReactionsRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        let mine = entry.data.reactions ?? []
        let theirs = entry.data.botReactionGroups
            .map { (emoji: $0.emoji, bots: $0.bots.compactMap { model.bots[$0] }) }
            .filter { !$0.bots.isEmpty }
        if !mine.isEmpty || !theirs.isEmpty {
            HStack(spacing: 4) {
                ForEach(mine, id: \.self) { emoji in
                    Button { model.react(entry, emoji) } label: {
                        Text(emoji)
                            .font(.system(size: 15))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Palette.surface, in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(PressScale())
                    .help("Remove \(emoji)")
                    .accessibilityLabel("Remove reaction \(emoji)")
                    .transition(.scale.combined(with: .opacity))
                }
                ForEach(theirs, id: \.emoji) { group in
                    HStack(spacing: 4) {
                        Text(group.emoji).font(.system(size: 15))
                        HStack(spacing: -5) {
                            ForEach(group.bots.prefix(3)) { bot in CharacterAvatar(bot: bot, size: 16, animated: false) }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Palette.surface, in: Capsule())
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("\(group.bots.map(\.name).joined(separator: ", ")) reacted \(group.emoji)")
                    .transition(.scale.combined(with: .opacity))
                }
            }
        }
    }
}

/// iPhone: a row renders again only when what it shows changed, so a reply being written
/// elsewhere in the chat skips it.
extension ChatRow: @MainActor Equatable {
    static func == (a: Self, b: Self) -> Bool {
        a.entry == b.entry && a.groupStart == b.groupStart && a.chat?.isGroup == b.chat?.isGroup
            && a.chat?.isWorking == b.chat?.isWorking && (a.reply == nil) == (b.reply == nil)
            && (a.rewind == nil) == (b.rewind == nil)
    }
}
