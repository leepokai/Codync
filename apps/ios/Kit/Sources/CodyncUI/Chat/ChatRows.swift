import CodyncKit
import SwiftUI

/// The rows a conversation is made of.

/// One chat-visible entry in a chat, with what can be done to it.
struct ChatRow: View {
    let entry: Entry
    let groupStart: Bool
    /// The bot or group the chat belongs to.
    let chat: Bot?
    /// Quotes this message in the composer; nil where it can't be.
    var reply: (() -> Void)?
    /// Opens the message's text to select a part of it; offered on a message that has text.
    var selectText: (() -> Void)?
    /// Asks to rewind the chat to this message of the user's; nil where it can't be (a group, an older computer).
    var rewind: (() -> Void)?
    /// A failure notice's "Add a fallback" or "Open Sandbox settings": the bot's settings.
    var openSettings: (() -> Void)?
    /// An artifact card's artifact, full size.
    var openArtifact: ((ArtifactRef) -> Void)?
    /// A voice call's line: the call's conversation.
    var openCall: (() -> Void)?
    /// A tap on the message's quote: brings the quoted message (its id) into view.
    var openQuote: ((String) -> Void)?
    /// A `Planning · …` or `Working from plan · …` notice, or a thread's question: that thread, by task id.
    var openPlanThread: ((_ task: String, _ opened: AnalyticsEvent?) -> Void)?
    /// A `Plan saved · v3 · …` row in a plan thread: that version of the plan.
    var openPlanVersion: ((Int) -> Void)?
    /// A group member's line about a task it started there: that member's thread.
    var openGroupTask: ((GroupTask) -> Void)?
    /// In a conversation between bots, the author's thread that asked.
    var openAsker: ((_ bot: String, _ task: String) -> Void)?
    @Environment(BotStore.self) private var model
    /// The thread this row shows in, whose cards a typed answer goes to; nil in a chat.
    @Environment(\.workThread) private var thread
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        switch entry.kind {
        case "user":
            VStack(alignment: .trailing, spacing: Space.s4) {
                if chat?.conversation != nil { Text(entry.date, style: .time).font(.caption).foregroundStyle(Palette.secondary) }
                if let computer = entry.data.fromComputer {
                    Text(L10n.fill(L10n.tr("From {computer}"), ["computer": computer])).font(.caption).foregroundStyle(Palette.secondary)
                }
                UserBubble(entry: entry, reply: reply, selectText: selectText, openQuote: openQuote, rewind: rewind)
                ReactionsRow(entry: entry)
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.botReactions)
            .padding(.top, groupStart ? Space.s12 : Space.s4)
        case "agent":
            VStack(alignment: .leading, spacing: Space.s4) {
                if let chat, chat.isGroup, groupStart { MessageHead(chat: chat, entry: entry, openAsker: openAsker) }
                AgentBubble(entry: entry, reply: reply, selectText: selectText, openArtifact: openArtifact, openQuote: openQuote,
                            openGroupTask: chat?.isGroup == true ? openGroupTask : nil)
                ReactionsRow(entry: entry)
                    .padding(.leading, chat?.isGroup == true ? AuthorLabel.face + Space.s8 : 0)
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.botReactions)
            .padding(.top, groupStart ? Space.s12 : Space.s4)
        case "permission":
            VStack(alignment: .leading, spacing: Space.s4) {
                if chat?.isGroup == true { AuthorLabel(botId: entry.data.author, from: entry.data.fromThread, owned: chat?.hasTwoBots ?? true, openAsker: openAsker) }
                PermissionCard(entry: entry, hostName: model.hostName, answering: model.answering[entry.id]) { option in
                    model.respond(entry, option: option)
                }
            }
            .padding(.top, Request.isSettled(entry) ? Space.s4 : Space.s12)
        default:
            if entry.kind == "notice", entry.data.decision == true {
                DecisionCard(entry: entry, answering: model.answering[entry.id]) { option in
                    model.decide(entry, option: option)
                } reply: { text in
                    // A card in a thread's own transcript (a plan thread's) is answered in that thread.
                    if let thread { model.send(text, to: thread) } else { model.send(text, to: entry.botId) }
                } sendNow: {
                    model.steer(entry)
                }
                .padding(.top, Space.s12)
            } else if let request = entry.data.connectionRequest {
                ConnectionRequestCard(entry: entry, request: request).padding(.top, Space.s12)
            } else if let round = entry.data.round {
                RoundDivider(round: round)
            } else if let conclusion = entry.data.conclusion {
                ConclusionCardView(conclusion: conclusion).padding(.vertical, Space.s6)
            } else if entry.data.newSession == true {
                SessionDivider(text: entry.data.text ?? "New session").padding(.top, Space.s10)
            } else if let card = entry.data.handoff {
                HandoffCardRow(entry: entry, card: card).padding(.top, Space.s10)
            } else if let change = entry.data.agentSwitch {
                AgentSwitchRow(entry: entry, change: change).padding(.top, Space.s10)
            } else if let resend = entry.data.resend, let line = resend.line() {
                ResendRow(entry: entry, resend: resend, line: line).padding(.top, Space.s10)
            } else if let line = entry.data.modelFallback?.line() {
                Label(line, systemImage: "arrow.turn.down.right")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, Space.s10)
            } else if entry.data.continueChain == true {
                ContinueChainRow(entry: entry).padding(.top, Space.s10)
            } else if entry.data.projectSettings != nil {
                ProjectSettingsOfferRow(entry: entry).padding(.top, Space.s10)
            } else if let link = entry.data.planThread, !link.id.isEmpty, let openPlanThread {
                PlanNoticeRow(text: L10n.tr(entry.data.text ?? ""), icon: SlashCommands.plan.icon) { openPlanThread(link.id, nil) }
                    .padding(.top, Space.s10)
            } else if let doc = entry.data.planDoc, let openPlanVersion {
                PlanNoticeRow(text: L10n.tr(entry.data.text ?? ""), icon: "doc.text") { openPlanVersion(doc.version) }
                    .padding(.top, Space.s10)
            } else if entry.data.call != nil, let openCall {
                CallLineRow(entry: entry, open: openCall).padding(.top, Space.s6)
            } else {
                NoticeRow(entry: entry, openSettings: openSettings).padding(.top, Space.s10)
            }
        }
    }
}

/// Where the user started a new session: the messages above it stay in sight, but the agent heard none of them.
struct SessionDivider: View {
    let text: String

    var body: some View {
        HStack(spacing: Space.s10) {
            rule
            Text(L10n.tr(text)).font(.footnote).foregroundStyle(Palette.tertiary).multilineTextAlignment(.center).layoutPriority(1)
            rule
        }
        .accessibilityElement(children: .combine)
    }

    private var rule: some View {
        Rectangle().fill(Palette.border).frame(minWidth: Space.s16, minHeight: 1, maxHeight: 1)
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
            .padding(.top, Space.s16)
            .padding(.bottom, Space.s6)
    }
}

/// Over a bot's message in a group and on a page: who wrote it, whom it asks, each with how its answer stands until it is
/// there, and when.
private struct MessageHead: View {
    let chat: Bot
    let entry: Entry
    let openAsker: ((_ bot: String, _ task: String) -> Void)?

    var body: some View {
        let asked = chat.asked(by: entry.data)
        if asked.isEmpty {
            HStack(spacing: Space.s8) { author; when }
        } else {
            WrapLayout(spacing: Space.s8, lineSpacing: Space.s4, fill: .greedy) {
                author
                HStack(spacing: Space.s8) {
                    Text(verbatim: "→").font(.subheadline).foregroundStyle(Palette.tertiary).accessibilityHidden(true)
                    if let first = asked.first { AskedName(one: first) }
                }
                ForEach(asked.dropFirst()) { AskedName(one: $0) }
                when
            }
        }
    }

    private var author: some View {
        AuthorLabel(botId: entry.data.author, from: entry.data.fromThread, owned: chat.hasTwoBots, openAsker: openAsker)
    }

    private var when: some View {
        HStack(spacing: Space.s8) {
            if entry.data.fromChat == true { Text(L10n.tr("From main chat")).foregroundStyle(Palette.tertiary) }
            Text(entry.date, style: .time).foregroundStyle(Palette.secondary)
        }
        .font(.caption)
        .lineLimit(1)
        .layoutPriority(1)
    }
}

/// One a message asks, by its mark and its name in its color.
private struct AskedName: View {
    let one: Asked
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = one.bot.flatMap { model.side($0) }
        HStack(spacing: Space.s4) {
            if let bot { PartyMark(bot: bot.id) }
            Text(one.name)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(bot.map { AvatarPalette.color($0.avatarColor) } ?? Palette.secondary)
                .lineLimit(1)
            if let state = one.stands, state != .answered { AnswerMark(state: state) }
        }
        .accessibilityElement(children: .combine)
    }
}

/// What led to the answer above it, as one line that opens in place.
struct StepsLine: View {
    let steps: [Entry]

    var body: some View {
        FoldLine(label: steps.count == 1 ? L10n.tr("1 step") : L10n.fill(L10n.tr("{count} steps"), ["count": "\(steps.count)"]),
                 opened: .conversationUnfolded(.steps, count: steps.count), leading: true) {
            ForEach(Entry.nested(steps), id: \.entry.id) { StepRow(entry: $0.entry).nested($0.depth) }
        }
        .padding(.trailing, Space.s40)
    }
}

/// Who is answering in the group or on the page `chat`, a row each, and whoever goes last and sums up, from the start.
struct AnsweringRows: View {
    let chat: Bot
    let entries: [Entry]
    @AppStorage(ThinkingDetails.storageKey) private var details = false
    @Environment(BotStore.self) private var model
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            ForEach(chat.answering) { one in
                // Beside its name, or under it where the text is large.
                let line = typeSize >= .xLarge ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.s4)) : AnyLayout(HStackLayout(alignment: .top, spacing: Space.s8))
                line {
                    name(one)
                    if one.working {
                        WorkingIndicator(now: WorkingNow(one), steps: details ? Entry.steps(of: one, in: entries) : []).id(one.startedAt)
                    } else {
                        Text(L10n.tr(one.sumsUp ? "Sums up at the end" : "Waiting"))
                            .font(.footnote)
                            .foregroundStyle(Palette.tertiary)
                            .frame(minHeight: 44)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func name(_ one: Answering) -> some View {
        let bot = model.side(one.bot ?? one.id)
        return HStack(spacing: Space.s8) {
            if let bot { CharacterAvatar(bot: bot, size: AuthorLabel.face, animated: false) }
            Text(one.name)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(bot.map { AvatarPalette.color($0.avatarColor) } ?? Palette.secondary)
                .lineLimit(1)
        }
        .frame(minHeight: 44)
    }
}

/// Who wrote a message in a group: their avatar and name in their color. A thread (`from`) is named by its title under its
/// bot's avatar, with its bot's name after it where `owned`: a page with two bots'.
struct AuthorLabel: View {
    static let face: CGFloat = 26
    let botId: String?
    /// The author's thread that wrote it, in a conversation.
    var from: ThreadSender?
    var owned = true
    var openAsker: ((_ bot: String, _ task: String) -> Void)?
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = botId.flatMap(model.side) ?? from?.botId.flatMap(model.bot)
        HStack(spacing: Space.s8) {
            if let bot { CharacterAvatar(bot: bot, size: Self.face, animated: false) }
            let color = bot.map { AvatarPalette.color($0.avatarColor) } ?? Palette.secondary
            if let from, from.titleHidden != true {
                ThreadName(from: from, owner: owned ? bot?.name : nil, color: color, open: openAsker)
            } else {
                Text(model.authorName(bot?.id ?? botId))
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(color)
                    .lineLimit(1)
                    .layoutPriority(1)
                // Its title is hidden: words that say nothing of it.
                if let from { Text(from.source).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1) }
            }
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
            Text(verbatim: "“\(MessagePreview.text(text))”").lineLimit(1)
        } icon: {
            Image(systemName: "text.bubble")
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.fill(L10n.tr("Replying to {text}"), ["text": text]))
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
        VStack(alignment: .trailing, spacing: Space.s4) {
            if let attachments = entry.data.attachments, !attachments.isEmpty {
                AttachmentList(attachments: attachments, botId: entry.botId, menu: menu)
            }
            if !(entry.data.text ?? "").isEmpty || entry.data.replyTo != nil { text }
                status
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, Space.s40)
    }

    private var text: some View {
            VStack(alignment: .leading, spacing: Space.s4) {
                if let quote = entry.data.replyTo { QuoteLine(text: quote.text, open: openQuote.map { open in { open(quote.id) } }) }
                if let text = entry.data.sentText(), !text.isEmpty {
                    let commands = SlashCommands.sent(entry, in: thread, model: model)
                    words(text, marks: SlashCommands.capsuleWords(text, commands: commands, later: entry.data.userWrote), commands: commands)
                }
            }
                .padding(.horizontal, Space.s16)
                .padding(.vertical, Space.s10)
                .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous))
                .contextActions(reactions: thread == nil ? menu.reactions : nil) { menu.textItems() }
                .task(id: entry.id) { reportUnresolved() }
    }

    /// A command with no bot to read it from shows as text: what this bubble once did in a thread. Counted once per
    /// message, so a later version shows whether it still happens.
    private func reportUnresolved() {
        guard entry.data.text?.hasPrefix("/") == true, model.bot(SlashCommands.botId(of: entry, in: thread)) == nil,
              Self.unresolvedReported.insert(entry.id).inserted else { return }
        Analytics.shared.capture(.commandBubbleUnresolved(thread == nil ? .chat : .thread))
    }

    /// The messages `commandBubbleUnresolved` went for this run: a lazy row's task runs again as it scrolls back into view.
    @MainActor private static var unresolvedReported: Set<String> = []

    /// The text, each command it names where it acts (`marks`, character offsets) drawn inline as its capsule.
    private func words(_ text: String, marks: [Range<Int>], commands: [SlashCommand]) -> some View {
        CapsuleWords(text: text, marks: marks, commands: commands, agentRegistry: model.agentRegistry)
    }

    private var menu: MessageMenu {
        let rewinds = rewind.map { [MenuItem("Rewind to here", icon: "clock.arrow.circlepath", action: $0)] } ?? []
        return MessageMenu.of(entry, reactions: model.reactionPick(entry), reply: reply, selectText: selectText,
                              more: rewinds + deletes)
    }

    /// A message that didn't go is deleted from its long-press menu, not from a button under it.
    private var deletes: [MenuItem] {
        guard entry.data.status == "failed" else { return [] }
        return [MenuItem("Delete", icon: "trash", destructive: true) { model.discard(entry, in: thread) }]
    }

    @ViewBuilder private var status: some View {
        switch entry.data.status {
        case "sending":
            Text(L10n.tr("Sending…")).font(.caption2).foregroundStyle(Palette.tertiary)
        case "failed":
            FailedSendLine { model.retry(entry, in: thread) }
        case "cancelled":
            Text(L10n.tr("Not sent — stopped")).font(.caption2).foregroundStyle(Palette.tertiary)
        case "waiting", "held":
            HStack(spacing: Space.s10) {
                Text(L10n.tr("Waiting for the computer to come online")).foregroundStyle(Palette.tertiary)
                Button(L10n.tr("Cancel"), systemImage: "xmark.circle") { model.cancelQueued(entry) }
                    .labelStyle(.iconOnly)
                    .help(L10n.tr("Don't send"))
                    .accessibilityLabel(L10n.tr("Don't send"))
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
    var reply: (() -> Void)?
    var selectText: (() -> Void)?
    var openArtifact: ((ArtifactRef) -> Void)?
    var openQuote: ((String) -> Void)?
    var openGroupTask: ((GroupTask) -> Void)?
    @Environment(BotStore.self) private var model
    /// In a task's thread a message has Copy and Select Text: reactions are the chat's.
    @Environment(\.workThread) private var thread
    /// A long message in a conversation between bots, unfolded.
    @State private var unfolded = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            // The message the bot answers (`reply_to`), above its bubble.
            if let quote = entry.data.replyTo { QuoteLine(text: quote.text, open: openQuote.map { open in { open(quote.id) } }).padding(.horizontal, Space.s16) }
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
                        text
                            .padding(.horizontal, Space.s16)
                            .padding(.vertical, Space.s10)
                            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous))
                    }
                }
                .contextActions(reactions: thread == nil ? menu.reactions : nil) {
                    // A voice note's Download follows Copy and Select Text, as on Android.
                    menu.textItems(more: entry.data.voiceNoteFile.map { [downloadItem($0)] } ?? [])
                }
            }
            WorkThreadLine(data: entry.data).padding(.leading, Space.s4)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, Space.s40)
    }

    /// The message's words, a long one folded inside the bubble.
    @ViewBuilder private var text: some View {
        let words = MarkdownText(entry.data.text ?? "").equatable()
        if entry.data.foldable == true { MessageFold(expanded: $unfolded) { words } } else { words }
    }

    /// A voice-note bubble's Download row: the player's own action, on the menu.
    private func downloadItem(_ file: SharedFile) -> MenuItem {
        let downloading = model.fileDownloads.isDownloading(file.id)
        return MenuItem(downloading ? "Cancel download" : "Download", icon: "arrow.down.to.line") {
            Motion.animate { model.fileDownloads.toggle(client: model.client, entryId: entry.id, botId: entry.botId, file: file) }
        }
    }

    private var menu: MessageMenu {
        MessageMenu.of(entry, reactions: model.reactionPick(entry), reply: reply, selectText: selectText)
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
            VStack(alignment: .leading, spacing: Space.s4) {
                Label(head, systemImage: "checklist").foregroundStyle(Palette.text)
                if let summary { Text(summary).foregroundStyle(Palette.secondary) }
            }
            .multilineTextAlignment(.leading)
            .padding(.horizontal, Space.s16)
            .padding(.vertical, Space.s10)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityHint(L10n.tr("Open thread"))
    }
}

struct NoticeRow: View {
    let entry: Entry
    var openSettings: (() -> Void)?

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
            VStack(alignment: .leading, spacing: Space.s10) {
                Label {
                    Text(L10n.tr(text)).font(.footnote).foregroundStyle(Palette.text)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger)
                }
                WorkThreadLine(data: entry.data)
                if entry.data.addFallback == true, let openSettings {
                    Button(L10n.tr("Add a fallback"), action: openSettings).buttonStyle(.secondary)
                }
                if entry.data.sandboxSettings == true, let openSettings {
                    Button(L10n.tr("Open Sandbox settings"), action: openSettings).buttonStyle(.secondary)
                }
            }
            .padding(Space.s12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.dangerTint, in: RoundedRectangle(cornerRadius: Radius.m))
            .copyActions(L10n.tr(text))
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
        VStack(spacing: Space.s8) {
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

/// What a turn does right now, since when, and whether it waits for the user.
struct WorkingNow {
    let activity: String
    let startedAt: Int64?
    let needsYou: Bool

    init(_ bot: Bot) {
        (activity, startedAt, needsYou) = (bot.activity, bot.startedAt, bot.needsYou)
    }

    init(_ one: Answering) {
        (activity, startedAt, needsYou) = (one.activity ?? "", one.startedAt, one.needsYou == true)
    }
}

/// A turn's current activity and elapsed time; with thinking details on (Settings), a tap unfolds its steps.
struct WorkingIndicator: View {
    let now: WorkingNow
    let steps: [Entry]
    @AppStorage(ThinkingDetails.storageKey) private var details = false
    @State private var expanded = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    private var open: Bool { details && expanded }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            if details {
                Button {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { expanded.toggle() }
                } label: {
                    status.contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint(L10n.tr(open ? "Hide steps" : "Show steps"))
                .accessibilityValue(L10n.tr(open ? "Expanded" : "Collapsed"))
            } else {
                status
            }
            if open {
                WorkingSteps(steps: steps)
                    .padding(.top, Space.s12)
                    .transition(.opacity)
            }
        }
        .padding(.horizontal, Space.s16)
        .padding(.vertical, Space.s12)
        .frame(maxWidth: open ? .infinity : nil, alignment: .leading)
        .background(Palette.bubbleAgent, in: shape)
        // Folding steps never cross the pill's edge.
        .clipShape(shape)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, Space.s40)
    }

    private var status: some View {
        HStack(spacing: Space.s8) {
            ThinkingOrb(state: now.needsYou ? .listening : .working, size: 16, color: now.needsYou ? Palette.warning : Palette.secondary)
            // The time beside what it does, or under it where the text is large and would leave that no room.
            let words = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.s4)) : AnyLayout(HStackLayout(spacing: Space.s8))
            words {
                Text(L10n.tr(now.activity.isEmpty ? "Working…" : now.activity))
                    .font(.subheadline)
                    .foregroundStyle(now.needsYou ? Palette.warning : Palette.secondary)
                    .lineLimit(1)
                    .frame(maxWidth: open ? .infinity : nil, alignment: .leading)
                if let started = now.startedAt {
                    Text(Date(milliseconds: started), style: .timer)
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(Palette.tertiary)
                }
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

/// The turn's thinking, narration, tool calls and plan: hugs them, scrolls once they're taller than
/// 280 points, and keeps the newest in view. One scroll view, so what the reader unfolds stays unfolded.
/// A turn can have none yet: Claude's thinking text arrives as its thinking ends.
private struct WorkingSteps: View {
    let steps: [Entry]

    var body: some View {
        CappedHeight(max: 280) {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.s10) {
                    if steps.isEmpty { Text(L10n.tr("Nothing yet.")).foregroundStyle(Palette.tertiary) }
                    ForEach(Entry.nested(steps), id: \.entry.id) { StepRow(entry: $0.entry).nested($0.depth) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .defaultScrollAnchor(.bottom)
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
            .map { (emoji: $0.emoji, bots: $0.bots.compactMap(model.side)) }
            .filter { !$0.bots.isEmpty }
        if !mine.isEmpty || !theirs.isEmpty {
            WrapLayout(spacing: Space.s4, fill: .greedy) {
                ForEach(mine, id: \.self) { emoji in
                    Button { model.react(entry, emoji) } label: {
                        Text(emoji)
                            .font(.subheadline)
                            .padding(.horizontal, Space.s8)
                            .padding(.vertical, Space.s4)
                            .background(Palette.surface, in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(PressScale())
                    .help(L10n.fill(L10n.tr("Remove reaction {emoji}"), ["emoji": emoji]))
                    .accessibilityLabel(L10n.fill(L10n.tr("Remove reaction {emoji}"), ["emoji": emoji]))
                    .transition(.scale.combined(with: .opacity))
                }
                ForEach(theirs, id: \.emoji) { group in
                    HStack(spacing: Space.s4) {
                        Text(group.emoji).font(.subheadline)
                        HStack(spacing: -Space.s4) {
                            ForEach(group.bots.prefix(3)) { bot in CharacterAvatar(bot: bot, size: 16, animated: false) }
                        }
                    }
                    .padding(.horizontal, Space.s8)
                    .padding(.vertical, Space.s4)
                    .background(Palette.surface, in: Capsule())
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(L10n.fill(L10n.tr("{names} reacted {emoji}"),
                                                   ["names": group.bots.map(\.name).joined(separator: ", "), "emoji": group.emoji]))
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
        a.entry == b.entry && a.groupStart == b.groupStart && a.chat?.isGroup == b.chat?.isGroup && a.chat?.sides == b.chat?.sides
            && a.chat?.isWorking == b.chat?.isWorking && (a.reply == nil) == (b.reply == nil)
            && (a.rewind == nil) == (b.rewind == nil)
    }
}
