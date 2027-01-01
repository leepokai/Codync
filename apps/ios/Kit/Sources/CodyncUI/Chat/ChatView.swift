import CodyncKit
import SwiftUI
import UIKit

/// One endless conversation with a bot or a group chat. Only deliberate messages show
/// here; tool calls and thinking unfold under the working indicator while a turn runs. Any
/// message can be quoted in a reply.
public struct ChatView: View {
    let botId: String
    /// From a conversation pushed over the bot's own chat back to it.
    let conversationAnchor: String?
    let goHome: (() -> Void)?
    /// Nil where another page opened it.
    let tabs: ChatOnTabs?

    /// The Bots tab's chat.
    public init(botId: String, tabs: ChatOnTabs) {
        self.botId = botId
        self.tabs = tabs
        conversationAnchor = nil
        goHome = nil
    }

    init(botId: String, goHome: (() -> Void)?, conversationAnchor: String?) {
        self.conversationAnchor = conversationAnchor
        self.botId = botId
        self.goHome = goHome
        tabs = nil
    }

    @Environment(BotStore.self) var model
    @AppStorage(RoutineRuns.storageKey) var routineRuns = true
    @AppStorage(ThinkingDetails.storageKey) var thinkingDetails = false
    /// What the composer's next send quotes: a message, or the part of it the user selected.
    @State var replyingTo: ReplyQuote?
    /// The text open for selecting a part of it.
    @State var selectingText: TextSelecting?
    /// The message a rewind waits to be confirmed for.
    @State var rewinding: RewindTarget?
    /// The conversation a capsule in this chat opened.
    @State var pushedChat: PushedChat?
    @State var openArtifact: ArtifactTarget?
    @State var openCall: Entry?
    @State var editingGroup = false
    @State var details: DetailsRequest?
    /// A picture in the chat, full size.
    @State var viewingImage: ImageViewing?
    @State var previewing: FilePreviewing?
    @State var calling = false
    @State var callSpeaking = false
    @State var interruptCall: (() -> Void)?
    /// The chat stays on the newest message until the reader scrolls away.
    @State var following = true
    @State var loadingEarlier = false
    /// The earlier-messages row is on screen.
    @State var earlierInSight = false
    /// Find in the conversation; nil while its bar is closed.
    @State var find: ConversationFind?
    /// Bumped to bring the shown match's message into view (a new text, a step).
    @State var findReveal = 0
    /// The card last brought into view from the bot's details, or the message a tapped quote quotes.
    @State var revealed: ConversationReveal?
    /// The thread pushed over the chat: a plan thread a `Planning · …` notice opened, or a group member's task its line
    /// in the group opened.
    @State var pushedThread: PushedThread?
    @Environment(\.accessibilityReduceMotion) var reduceMotion

    var bot: Bot? { model.bot(botId) }
    /// The bot's work in the background, shown in its own chat only.
    private var work: WorkSections { WorkSections(bot.flatMap { $0.isGroup ? nil : $0.work } ?? []) }

    /// The messages, the composer and the find bar, without the platform's top chrome.
    private var chat: some View {
        let items = chatItems
        let matches = find.map { ConversationFind.matches(in: Self.findable(items), query: $0.query) } ?? []
        // A card or quote brought into view since find's last step is what the chat shows, without find's match.
        let shown = revealed?.step == findReveal ? nil : find?.index(in: matches).map { matches[$0] }
        return transcript(items, shown: shown)
        .background(Palette.background)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: Space.s6) {
                if let mismatch = model.mismatch {
                    // Nothing sent now could be read on the other side.
                    UpdateNeededCard(store: model, mismatch: mismatch)
                        .padding(.horizontal, Space.s16)
                        .padding(.bottom, Space.s8)
                        .transition(.opacity)
                } else {
                    if !work.isIdle {
                        WorkCapsule(botId: botId, work: work) { details = DetailsRequest() }
                            .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                    BrowserCapsuleSlot(id: botId, name: bot?.name ?? "") {
                        Composer(botId: botId, replyingTo: $replyingTo,
                                 queued: model.messages(botId).hidingCalls().queue(working: busy),
                                 onCall: !calling && bot != nil && bot?.ownedBy == nil ? { calling = true } : nil,
                                 onInterrupt: callSpeaking ? interruptCall : nil,
                                 bottom: tabs == nil ? Space.s16 : Space.s8)
                    }
                    ConversationHeldCaption(conversation: bot, home: goHome ?? ownChat)
                }
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: model.mismatch)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: work.isIdle)
            .overTabs(room: tabs?.room, readsBack: tabs?.readsBack)
        }
        // Grok Bot's call: a bar floating over the chat, which stays readable and usable.
        .overlay(alignment: .top) {
            VStack(spacing: Space.s8) {
                if calling {
                    CallView(botId: botId, isSpeaking: $callSpeaking, interrupt: $interruptCall) {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { calling = false }
                    }
                        .transition(.move(edge: .top).combined(with: .opacity))
                }
                if let open = find {
                    // Not `Binding($find)`: its force unwrap crashes when the closing bar's binding updates once more.
                    let binding = Binding { find ?? open } set: { if find != nil { find = $0 } }
                    FindBar(find: binding, matches: matches, step: { stepFind($0, in: matches) }, close: { closeFind(in: matches) })
                        .transition(.move(edge: .top).combined(with: .opacity))
                }
            }
            .padding(.top, Space.s4)
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: calling)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: find == nil)
        // A new text shows its first match; it counts as searched once typing pauses.
        .onChange(of: find?.query) { findReveal += 1 }
        // The first match found is held, so earlier messages with matches loading above don't move it.
        .onChange(of: find?.shown == nil && !matches.isEmpty) { find?.pin(matches) }
        .task(id: chatItems.isEmpty) {
            guard let conversationAnchor, !chatItems.isEmpty else { return }
            for _ in 0..<5 {
                if row(of: conversationAnchor) != nil || !model.canLoadOlder(botId) { break }
                guard await model.loadOlder(botId), !Task.isCancelled else { return }
            }
            // A round is read from its divider on.
            if let row = row(of: conversationAnchor) { reveal(row.id, fromStart: row.beginsRound) }
        }
        .task(id: find?.query) {
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { reportFind(found: !matches.isEmpty) }
        }
        .readsInstalledSkills()
    }

    // MARK: find

    /// The text find searches: each message's own words, not separators, notices or exchanges.
    static func findable(_ items: [ChatItem]) -> [(id: String, text: String)] {
        items.compactMap { item in
            guard case let .entry(e, _) = item.kind, e.kind == "user" || e.kind == "agent", let text = e.data.text else { return nil }
            return (item.id, text)
        }
    }

    func openFind() {
        guard find == nil else { return }
        revealed = nil
        Analytics.shared.capture(.conversationFindOpened)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { find = ConversationFind() }
    }

    private func stepFind(_ forward: Bool, in matches: [ConversationFind.Match]) {
        find?.step(forward: forward, in: matches)
        findReveal += 1
        reportFind(found: !matches.isEmpty)
    }

    /// Closing clears the highlight with the bar.
    private func closeFind(in matches: [ConversationFind.Match]) {
        reportFind(found: !matches.isEmpty)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { find = nil }
    }

    private func reportFind(found: Bool) {
        if let event = find?.searched(found: found) { Analytics.shared.capture(event) }
    }

    private var isCovered: Bool { pushedChat != nil || pushedThread != nil }

    var conversation: some View {
        chrome(chat)
            // Another tab in front would end a call.
            .onChange(of: isCovered || calling, initial: true) { _, away in tabs?.covered.wrappedValue = away }
            .onChange(of: tabs?.covered.wrappedValue) { _, covered in
                if covered == false, isCovered { (pushedChat, pushedThread) = (nil, nil) }
            }
            .onChange(of: tabs?.returns) { following = true }
            .readingConversation(botId)
            .task(id: model.reachToRead(botId)) { await model.readGroup(botId) }
            .onChange(of: model.detailsRequest?.botId, initial: true) { _, _ in
                if let tab = model.takeDetailsRequest(for: botId) { details = DetailsRequest(tab: tab) }
            }
            .onChange(of: model.cardRequest?.task.id, initial: true) { _, _ in
                if let task = model.takeCardRequest(for: botId) { showCard(task) }
            }
            .onChange(of: model.voiceCallRequest, initial: true) { _, _ in
                if model.takeVoiceCallRequest(for: botId) { startShortcutCall() }
            }
            // The details sheet's Library and the picture viewer present their own downloads.
            .fileExportSheet(model, botId: botId, active: details == nil && viewingImage == nil && previewing == nil)
            .imageViewer($viewingImage)
            .filePreviewer($previewing)
            .rewindDialog($rewinding)
            .textSelecting($selectingText)
            .codyncSheet(item: $openArtifact) { ArtifactView(target: $0) }
            .codyncSheet(item: $openCall) { CallConversationView(line: $0) }
            .codyncSheet(item: $details) { request in
                // A card is in this chat: another bot's details (a group member's) have none to go to.
                let own = (request.botId ?? botId) == botId
                BotDetailsView(botId: request.botId ?? botId, request: request, openCard: own ? { showCard($0) } : nil) { artifact in
                    details = nil
                    openArtifact = artifact
                }
            }
            .codyncSheet(isPresented: $editingGroup) {
                if let bot { GroupSheet(group: bot) }
            }
            .conversationDestination($pushedChat, model: model, overChat: bot?.isGroup != true)
            // The stack's root carries no store: the pushed thread gets this chat's.
            .navigationDestination(item: $pushedThread) {
                ThreadChatView(botId: $0.botId, task: $0.task)
                    .environment(model)
            }
    }

    /// Closes the details over the chat and brings the card `task` waits on into view, read from the computer first
    /// when this device doesn't hold it. One that can't be found leaves the chat where it was.
    private func showCard(_ task: WorkTask) {
        details = nil
        Task {
            let card = await model.card(for: task, in: botId)
            Analytics.shared.capture(.needsYouOpened(card == nil ? .noCard : .card))
            if let card { reveal(card.id) }
        }
    }

    /// Brings the row `id` into view, once.
    private func reveal(_ id: String, fromStart: Bool = false) {
        findReveal += 1
        revealed = ConversationReveal(id: id, step: findReveal, fromStart: fromStart)
    }

    /// A quote's tap: brings the quoted message into view (a user row is keyed by its nonce, not the entry id).
    /// ponytail: only among the loaded messages, like a card; page back until it is found if `quote_opened`
    /// shows `found: false` often.
    private func showQuoted(_ id: String) {
        let shown = row(of: id)?.id
        Analytics.shared.capture(.quoteOpened(found: shown != nil))
        if let shown { reveal(shown) }
    }

    /// The thread a row of this chat names (its bot's, else `bot`'s), an older one read from the computer first. `opened` counts once it opens.
    private func openThread(_ id: String, of bot: String? = nil, opened: AnalyticsEvent?) {
        let owner = bot ?? botId
        Task {
            do {
                guard let task = try await model.findTask(id, of: owner) else {
                    model.lastError = L10n.tr("That thread is no longer here")
                    return
                }
                if let opened { Analytics.shared.capture(opened) }
                pushedThread = PushedThread(botId: owner, task: task)
            } catch {
                model.lastError = error.localizedDescription
            }
        }
    }

    /// A member's line about a task it started in the group: that member's thread, as a plan notice opens its own; the
    /// member's chat once the task left its work.
    private func openGroupTask(_ link: GroupTask) {
        let target = GroupTask.target(found: model.task(link.task, of: link.bot), memberKnown: model.bot(link.bot) != nil)
        guard let target else { return }
        switch target {
        case .thread(let task):
            Analytics.shared.capture(.groupTaskOpened(found: true))
            pushedThread = PushedThread(botId: link.bot, task: task)
        case .chat:
            Analytics.shared.capture(.groupTaskOpened(found: false))
            model.selection = link.bot
        }
    }

    /// The chat's row that shows the entry `id`.
    private func row(of id: String) -> ChatItem? {
        chatItems.first { if case .entry(let e, _) = $0.kind { e.id == id } else { false } }
    }

    /// Open Live Mode from Shortcuts: closes whatever covers the chat, then starts the call.
    private func startShortcutCall() {
        pushedChat = nil
        openArtifact = nil
        editingGroup = false
        details = nil
        viewingImage = nil
        previewing = nil
        if model.fileDownloads.export?.botId == botId { model.fileDownloads.dismissExport() }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { calling = true }
    }

    // MARK: rows

    @ViewBuilder func row(_ item: ChatItem) -> some View {
        switch item.kind {
        case .separator(let date):
            TimeSeparator(date: date)
        case .requests(let entries):
            RequestRun(entries: entries, hostName: model.hostName)
                .padding(.top, Space.s4)
        case .conversation(let e, let link):
            ConversationCapsuleRow(owner: botId, link: link, anchor: e.data.conversationAnchor) { pushedChat = $0 }
        case .steps(let steps):
            StepsLine(steps: steps)
        case .talks(let entries):
            MoreRounds(owner: botId, entries: entries) { pushedChat = $0 }
        case .routineRuns(let e, let routine, let count):
            RoutineNoticeRow(entry: e, count: count) { openRoutine(routine) }
        case .entry(let e, let groupStart):
            if e.kind == "notice", let id = e.data.routineId {
                RoutineNoticeRow(entry: e) { openRoutine(id) }
            } else if let made = createdBot(e) {
                PlanNoticeRow(text: L10n.tr(e.data.text ?? ""), icon: "text.bubble", identifier: "created-bot-notice") { openCreated(made) }
                    .padding(.top, Space.s10)
            } else {
                ChatRow(entry: e, groupStart: groupStart, chat: bot,
                        // An update card takes the composer's place, so there's nothing to reply with.
                        reply: e.isReplyable && model.mismatch == nil ? { reply(to: e.replyQuote) } : nil,
                        selectText: { selectText(of: e) },
                        rewind: rewinds && e.isRewindable ? { rewinding = RewindTarget(entry: e, thread: nil) } : nil,
                        // In a group, the bot whose agent failed.
                        openSettings: { details = .settings(of: e.data.author ?? e.botId) },
                        openArtifact: { openArtifact = ArtifactTarget(botId: e.botId, id: $0.id, title: $0.title) },
                        openCall: { openCall = e },
                        openQuote: { showQuoted($0) },
                        openPlanThread: { openThread($0, opened: $1) },
                        openGroupTask: { openGroupTask($0) },
                        openAsker: { openThread($1, of: $0, opened: .outsideThreadOpened(.question)) })
                    .equatable()
            }
        }
    }

    /// The new bot a manager's `Created bot …` line opens, while it is still here.
    private func createdBot(_ e: Entry) -> Bot? {
        e.kind == "notice" ? e.data.createdBotId.flatMap(model.bot) : nil
    }

    private func openCreated(_ made: Bot) {
        Analytics.shared.capture(.createdBotOpened)
        model.selection = made.id
    }

    /// A bot's own chat on a computer that rewinds: the user's messages offer going back to them.
    private var rewinds: Bool { model.rewinds && bot?.isGroup == false }

    /// Opens a message's text, whose selected part can be replied to where the message takes a reply.
    private func selectText(of e: Entry) {
        let replies = e.isReplyable && model.supportsReplyPart
        selectingText = TextSelecting(text: e.data.sentText() ?? "", reply: replies ? { reply(to: e.replyQuote(part: $0)) } : nil)
    }

    private func reply(to quote: ReplyQuote) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { replyingTo = quote }
    }

    // MARK: chrome

    var connectionSubtitle: some View {
        HStack(spacing: Space.s6) {
            Group {
                if model.shownConnection == .connecting {
                    Spinner(size: 8)
                } else {
                    Image(systemName: connectionSymbol).font(.system(size: 8, weight: .medium))
                }
            }
            .frame(width: 12)
            .accessibilityHidden(true)
            HStack(spacing: Space.s4) {
                Text(L10n.tr(model.connectionLabel))
                    .lineLimit(1)
                    .truncationMode(.middle)
                if let devServerLabel {
                    Text("·")
                    if devServerSummary == .starting { Spinner(size: 8) }
                    Text(devServerLabel)
                        .monospacedDigit()
                        .lineLimit(1)
                        .foregroundStyle(devServerSummary == .failed ? Palette.danger : Palette.secondary)
                }
            }
        }
        .font(.mini.weight(.medium))
        .foregroundStyle(Palette.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([model.hostName, L10n.tr(connectionDescription), devServerLabel].compactMap(\.self).joined(separator: ", "))
        .help("\(model.hostName) · \(L10n.tr(connectionDescription))")
    }

    private var devServerSummary: DevServerSummary { DevServerSummary(bot?.devServers ?? []) }

    private var devServerLabel: String? {
        switch devServerSummary {
        case .none: nil
        case .starting: L10n.tr("Starting")
        case .failed: L10n.tr("Failed to start")
        case let .running(text): text
        }
    }

    private var connectionSymbol: String {
        guard model.connection == .online else { return "wifi.slash" }
        switch model.hostRoute {
        case .relay: return "cloud"
        case .direct: return "wifi"
        case nil: return "network"
        }
    }

    private var connectionDescription: String {
        if model.isWaking { return "Waking the computer…" }
        if model.isAsleep { return "Sleeping · wakes when you message" }
        switch model.shownConnection {
        case .connecting: return "Connecting"
        case .offline where model.mismatch != nil: return "Needs update"
        case .computerOffline, .offline: return "Offline"
        case .unauthorized: return "No access"
        case .unpaired: return "Not paired"
        case .online: break
        }
        if model.isCloudUpdating { return "Updating…" }
        if model.mismatch != nil { return "Needs update" }
        switch model.hostRoute {
        case .relay: return RelayCopy.connected(cloud: model.computer.cloud)
        case .direct: return "Connected over Wi-Fi or Tailscale"
        case nil: return "Connected"
        }
    }

    var title: some View {
        HStack(spacing: Space.s8) {
            Group {
                if let bot, bot.sides.count > 1 {
                    ConversationTitle(talk: bot)
                } else {
                    if let bot {
                        let size: CGFloat = 22
                        if bot.isGroup { GroupAvatar(members: model.members(of: bot), size: size) } else { CharacterAvatar(bot: bot, size: size) }
                    }
                    Text(bot?.name ?? "").lineLimit(1)
                    if let owner = bot?.ownedBy { OnComputer(owner: owner).font(.footnote) }
                }
            }
            .font(.footnote.weight(.semibold))
            .foregroundStyle(Palette.text)
            if let level = bot?.conversation?.level.flatMap(HeldLevel.init) { HeldLevelMark(level: level).font(.caption).layoutPriority(1) }
        }
        .fixedTextSize()
    }

    /// The title in one piece.
    private var fullName: String { bot?.talkName ?? "" }

    /// From a conversation opened on its own (a notification) to the bot's own chat; nil when another page opened it.
    private var ownChat: (() -> Void)? {
        guard tabs != nil, let home = bot?.members.first(where: { model.bot($0) != nil }) else { return nil }
        return { model.selection = home }
    }

    func openRoutine(_ id: String) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            details = DetailsRequest(tab: .details, routineId: id)
        }
    }
}

/// What a chat has from the tabs it is the first page of.
public struct ChatOnTabs {
    /// Whether a page opened from the chat stands over it or a call is on, for the tabs' row to give way. Set to false, that
    /// page closes.
    let covered: Binding<Bool>
    /// Whether its conversation is read back, for the row to give way too.
    let readsBack: Binding<Bool>
    /// Counts the taps on the chat's own tab, which bring it to its newest message. The Threads tab starts a thread instead.
    let returns: Int
    /// What the tabs' row takes over the chat's end.
    let room: CGFloat

    public init(covered: Binding<Bool>, readsBack: Binding<Bool>, returns: Int = 0, room: CGFloat) {
        self.covered = covered
        self.readsBack = readsBack
        self.returns = returns
        self.room = room
    }
}

/// A conversation pushed over the chat its capsule is in, opened at its entry `anchor`.
struct PushedChat: Hashable, Identifiable {
    var id: String
    var anchor: String?
}

extension View {
    /// The conversation a capsule opened, as the same page a group has; Back returns here. `overChat`: here is the bot's own
    /// chat, which the conversation's caption leads back to.
    func conversationDestination(_ chat: Binding<PushedChat?>, model: BotStore, overChat: Bool) -> some View {
        navigationDestination(item: chat) {
            // A pushed destination doesn't inherit this view's environment objects.
            ChatView(botId: $0.id, goHome: overChat ? { chat.wrappedValue = nil } : nil, conversationAnchor: $0.anchor)
                .environment(model)
        }
    }
}

// MARK: - Chat model

struct ChatItem: Identifiable {
    enum Kind {
        case separator(Date)
        case entry(Entry, groupStart: Bool)
        /// Approvals in a row that ended alike, as one line.
        case requests([Entry])
        /// One round of a conversation, or work handed out, as its capsule.
        case conversation(Entry, ConversationLink)
        /// What led to the answer above it, as one line.
        case steps([Entry])
        /// Talks in a row that are over and brought nothing here, as one line.
        case talks([Entry])
        /// One routine's runs in a row, as one counted line; `latest` has the routine's current name.
        case routineRuns(latest: Entry, routine: String, count: Int)
    }

    let id: String
    let kind: Kind

    /// Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's
    /// messages arrive whole (Grok Bot's `send_message`); what it writes along the way isn't shown. Talks in a row
    /// that brought nothing here fold into one line, so do approvals in a row that ended alike, and one
    /// routine's runs in a row however far apart: the line stands where its latest run would, with that run's
    /// separator before it. `steps`: what led to each answer is a line under it, where several bots answer.
    static func build(_ entries: [Entry], steps: Bool = false) -> [ChatItem] {
        var out: [ChatItem] = []
        // What each side did in each turn: several work at once, so what lies between two answers may be anyone's. A
        // message that asks somebody on the way is in no turn of its side's, and leaves that turn's steps for its answer.
        var led: [SideTurn: [Entry]] = [:]
        var lastDate: Date?
        var lastAuthor: String?
        // What came before the routine line at the end of `out`, for its separator.
        var dateBeforeLine: Date?
        for e in entries {
            if steps, let turn = SideTurn(e), e.isWorkingStep { led[turn, default: []].append(e) }
            guard e.isChat else { continue }
            let date = e.date
            // Bot-originated messages carry an empty nonce. Their entry IDs
            // distinguish them; only real nonces identify optimistic echoes.
            let id = if e.kind == "user", let nonce = e.data.clientNonce, !nonce.isEmpty { "user-\(nonce)" } else { e.id }
            if let routine = e.routineRun, let last = out.last {
                let line: (latest: Entry, count: Int)? = switch last.kind {
                case .entry(let prev, _): (prev, 1)
                case .routineRuns(let prev, _, let count): (prev, count)
                default: nil
                }
                if let line, line.latest.routineRun == routine {
                    out[out.count - 1] = ChatItem(id: last.id, kind: .routineRuns(latest: e, routine: routine, count: line.count + 1))
                    if out.count > 1, case .separator = out[out.count - 2].kind {
                        out[out.count - 2] = ChatItem(id: out[out.count - 2].id, kind: .separator(date))
                    } else if dateBeforeLine.map({ date.timeIntervalSince($0) > 3600 }) ?? true {
                        out.insert(ChatItem(id: "sep-\(last.id)", kind: .separator(date)), at: out.count - 1)
                    }
                    lastDate = date
                    continue
                }
            }
            if e.routineRun != nil { dateBeforeLine = lastDate }
            let link = e.conversationLink
            if let last = out.last, case .talks(let run) = last.kind, link?.foldsAway == true {
                out[out.count - 1] = ChatItem(id: last.id, kind: .talks(run + [e]))
                lastDate = date
                continue
            }
            if lastDate.map({ date.timeIntervalSince($0) > 3600 }) ?? true {
                out.append(ChatItem(id: "sep-\(id)", kind: .separator(date)))
                lastAuthor = nil
            }
            lastDate = date
            if let link {
                out.append(ChatItem(id: id, kind: link.foldsAway ? .talks([e]) : .conversation(e, link)))
                lastAuthor = nil
                continue
            }
            if Request.isSettled(e), let last = out.last {
                switch last.kind {
                case .entry(let prev, _) where Request.isSettled(prev):
                    out[out.count - 1] = ChatItem(id: last.id, kind: .requests([prev, e]))
                    continue
                case .requests(let run):
                    out[out.count - 1] = ChatItem(id: last.id, kind: .requests(run + [e]))
                    continue
                default: break
                }
            }
            // In a group each bot is its own author, and each thread of its that asks.
            let author = e.kind == "user" ? "user" : e.kind == "agent" ? speaker(e) : e.kind
            out.append(ChatItem(id: id, kind: .entry(e, groupStart: author != lastAuthor)))
            lastAuthor = (author == "user" || e.kind == "agent") ? author : nil
            // Those of a turn that ended without an answer are left out.
            if e.kind == "agent", let its = SideTurn(e).flatMap({ led.removeValue(forKey: $0) }) {
                out.append(ChatItem(id: "steps-\(id)", kind: .steps(its)))
            }
        }
        return out
    }

    /// One turn of one side.
    private struct SideTurn: Hashable {
        let side: String
        let turn: Int64

        init?(_ e: Entry) {
            guard let author = e.data.author else { return nil }
            (side, turn) = (author, e.turn)
        }
    }

    /// Who says `e` and to whom, which the head of a run of messages says.
    private static func speaker(_ e: Entry) -> String {
        let to = e.data.request?.to?.map(\.id) ?? []
        return (["agent", e.data.author ?? "", e.data.fromThread?.taskId ?? "", e.data.fromChat == true ? "chat" : ""] + to).joined(separator: ":")
    }

    var isUserMessage: Bool {
        if case let .entry(entry, _) = kind { entry.kind == "user" } else { false }
    }

    var beginsRound: Bool {
        if case let .entry(entry, _) = kind { entry.data.round != nil } else { false }
    }
}

/// The start of an empty group chat: who's in it and how the room works.
struct GroupIntroCard: View {
    let group: Bot
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: Space.s12) {
            GroupAvatar(members: model.members(of: group), size: 72)
            Text(group.name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            let names = model.members(of: group).map(\.name)
            if group.name != names.joined(separator: ", ") {
                Text(names.joined(separator: " · "))
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
            }
            if !group.description.isEmpty {
                Text(group.description)
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
            }
            Text(L10n.tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."))
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .padding(.top, Space.s4)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.s24)
    }
}

struct IntroCard: View {
    let bot: Bot
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: Space.s12) {
            CharacterAvatar(bot: bot, size: 72)
            Text(bot.name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            Text(bot.managedWorkspace
                 ? "\(model.backendName(bot.backend)) · \(L10n.tr("Own folder"))"
                 : L10n.fill(L10n.tr("{agent} in {path}"), ["agent": model.backendName(bot.backend), "path": bot.cwd]))
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            if !bot.description.isEmpty {
                Text(bot.description)
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
            }
            Text(L10n.tr("Tell it what you need. You'll get a notification when it's done or needs you."))
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .padding(.top, Space.s4)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.s24)
    }
}

/// The chat's working line. It reads the running turn's steps itself, so they don't draw the page again.
private struct ChatWorkingRow: View {
    let botId: String
    @Environment(BotStore.self) private var model

    var body: some View {
        if let bot = model.bot(botId) {
            // Each turn starts folded.
            if bot.answering.isEmpty {
                WorkingIndicator(now: WorkingNow(bot), steps: Entry.workingSteps(model.chat(botId))).id(bot.startedAt)
            } else {
                AnsweringRows(chat: bot, entries: model.chat(botId))
            }
        }
    }
}

extension ChatView {
    public var body: some View {
        conversation
            .tracked(.screenViewed(.chat))
    }

    private var working: Bool { bot?.isWorking(in: botId) == true && !model.isOffline }
    /// The bot works anywhere (a room, a routine): the user's messages here wait above the composer.
    private var busy: Bool { bot?.isWorking == true }

    /// Why the messages of a group another computer has can't be read now.
    private var away: String? { bot?.ownedBy?.unreadable() }

    /// iPhone's messages: all this device has, earlier ones from the computer as the reader
    /// scrolls up; the chat follows the newest message until they scroll away, and a reply is
    /// revealed steadily as it's written.
    /// What voice calls carried shows in each call's conversation, not in the chat.
    /// Messages waiting behind the bot's work show above the composer instead. Routines' run lines show unless Show
    /// routine runs is off.
    var chatItems: [ChatItem] {
        // Only what led to an answer needs the steps, which come in far more often than messages.
        let steps = thinkingDetails && bot?.isGroup == true
        let chat = steps ? model.chat(botId) : model.messages(botId)
        // While the computer that has the group can't be read, only what this device has yet to send shows.
        return ChatItem.build((away == nil ? chat : chat.filter { $0.id.hasPrefix("local-") }).hidingCalls().hidingQueue(working: busy).showingRoutineRuns(routineRuns),
                              steps: steps)
    }

    /// `shown`: the find's current match, whose message is highlighted and brought into view.
    func transcript(_ items: [ChatItem], shown: ConversationFind.Match?) -> some View {
        var rows: [ConversationRow] = []
        if moreOnComputer {
            rows.append(ConversationRow("earlier") {
                // A chat shorter than the screen never scrolls, so showing the row is the trigger; while it stays
                // in sight (a page of rows the chat hides, such as routines' run lines) it keeps paging.
                EarlierRow(scrolledTo: !following)
                    .onAppear { earlierInSight = true; showEarlier() }
                    .onDisappear { earlierInSight = false }
            })
        }
        if items.isEmpty || away != nil, let bot, !bot.isConversation {
            rows.append(ConversationRow("intro") {
                Group {
                    if let away {
                        GroupAwayCard(group: bot, words: away)
                    } else if bot.isGroup {
                        GroupIntroCard(group: bot)
                    } else {
                        IntroCard(bot: bot)
                    }
                }
                .padding(.top, Space.s40)
            })
        }
        rows += items.map { item in
            ConversationRow(item.id, isUserMessage: item.isUserMessage) {
                row(item)
                    .background(shown?.id == item.id ? Palette.findMatch : .clear)
                    .accessibilityAddTraits(shown?.id == item.id ? .isSelected : [])
            }
        }
        // Offline, "working" is only what the computer last said; don't show it as live.
        if working, away == nil {
            rows.append(ConversationRow("working", isStatus: true) { ChatWorkingRow(botId: botId).padding(.top, Space.s6) })
        }
        // Pull to refresh reconnects, like Reconnect in the computer menu, until the link is back.
        let reveal = shown.map { ConversationReveal(id: $0.id, step: findReveal) } ?? revealed
        return ConversationList(rows: rows, following: $following, reveal: reveal, nearTop: { showEarlier() }, refresh: {
            model.restartStream()
            _ = try? await model.ready()
        }, readsBack: tabs?.readsBack)
    }

    private var moreOnComputer: Bool {
        away == nil && model.canLoadOlder(botId)
    }

    /// The reader scrolled up to the top: fetch earlier messages from the computer.
    private func showEarlier() {
        guard moreOnComputer, !loadingEarlier else { return }
        loadingEarlier = true
        Task {
            let brought = await model.loadOlder(botId)
            loadingEarlier = false
            // Still in sight: the page didn't fill the screen. One that brought nothing (failed) waits for the row to show anew.
            if brought, earlierInSight { showEarlier() }
        }
    }

    /// The system navigation bar: the title opens the bot's details; the corner is the computer.
    func chrome(_ content: some View) -> some View {
        content
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        header
                        // The port shows here, so a tap on it opens the details too.
                        Button(action: openDetails) { connectionSubtitle }
                            .buttonStyle(.plain)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L10n.tr("Find in conversation"), systemImage: "magnifyingglass", action: openFind)
                }
                if model.screen != nil {
                    ToolbarItem(placement: .topBarTrailing) { computerButton }
                }
            }
    }

    /// Like Grok Bot: the bot at the top opens its details (a group's editor for a group).
    var header: some View {
        Button(action: openDetails) { title }
            // The bar's own style gives the title its full width, over the buttons beside it.
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.tr("{name}, view details").replacingOccurrences(of: "{name}", with: fullName))
    }

    private func openDetails() {
        // A conversation between bots is nobody's group to edit.
        if bot?.isConversation == true { return }
        if bot?.isGroup == true { editingGroup = true } else { details = DetailsRequest() }
    }

    /// Opens the computer's screen; pulses while this bot is operating it (watch, then take over).
    private var computerButton: some View {
        let operating = model.screen?.agentBot == botId
        return Button(L10n.tr("Computer"), systemImage: "desktopcomputer") {
            model.screenRequest = operating ? ScreenRequest(watching: botId) : ScreenRequest()
        }
        .symbolEffect(.pulse, options: .repeating, isActive: operating)
    }
}
