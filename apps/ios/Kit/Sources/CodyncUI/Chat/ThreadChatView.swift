import CodyncKit
import SwiftUI

extension EnvironmentValues {
    /// The task's thread the views under it write to: the composer, its waiting messages and the user's bubbles
    /// address it instead of the bot's chat. Nil in a chat.
    @Entry var workThread: WorkThread?
}

/// What a pushed thread chat shows: a task of a bot's (or of a computer's box without a bot), from the Threads tab.
public struct ThreadTarget {
    public var of: RosterItem
    public var task: WorkTask

    public init(of: RosterItem, task: WorkTask) {
        self.of = of
        self.task = task
    }
}

/// A thread pushed over a chat: a plan thread of the chat's bot, or a task of a group member's (`botId`).
struct PushedThread: Hashable {
    var botId: String
    var task: WorkTask
}

extension View {
    /// A pushed thread page's bar, the chat's: the system navigation bar's glass, its own back (and the swipe back),
    /// `title` in the middle, and on the right the thread's pull request (`pr`), then `trailing` sharing one capsule
    /// (Claude's header: the usage ring and ⋯); the content scrolls under it, softly.
    func threadBar(pr: PullRequest? = nil, @ViewBuilder title: () -> some View, @ViewBuilder trailing: () -> some View) -> some View {
        modifier(ThreadBar(title: title(), trailing: trailing(), pr: pr))
            .scrollEdgeEffectStyle(.soft, for: .top)
    }

    /// The bar with nothing on its right (a thread still to start).
    func threadBar(@ViewBuilder title: () -> some View) -> some View {
        threadBar(title: title) { EmptyView() }
    }
}

private struct ThreadBar<Title: View, Trailing: View>: ViewModifier {
    let title: Title
    let trailing: Trailing
    let pr: PullRequest?

    func body(content: Content) -> some View {
        content
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .principal) { title }
                if let pr {
                    ToolbarItem(placement: .topBarTrailing) { PullChip(pr: pr) }
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                }
                ToolbarItemGroup(placement: .topBarTrailing) { trailing }
            }
    }
}

public extension View {
    /// Pushes `thread` over this view in the chat's form (`ThreadChatView`), inside its navigation stack, with the tab
    /// bar hidden; `store` is its computer's, and `openChat` goes to its bot's chat. Put it outside what the stack swaps
    /// (a list and its empty states), so it pushes whichever shows.
    func threadChat(_ thread: Binding<ThreadTarget?>, store: @escaping (RosterItem) -> BotStore?,
                    openChat: @escaping (RosterItem, WorkTask) -> Void) -> some View {
        navigationDestination(isPresented: Binding(get: { thread.wrappedValue != nil }, set: { if !$0 { thread.wrappedValue = nil } })) {
            if let target = thread.wrappedValue, let store = store(target.of) {
                ThreadChatView(botId: target.of.bot.id, task: target.task, openChat: { openChat(target.of, $0) })
                    .environment(store)
                    .toolbar(.hidden, for: .tabBar)
            }
        }
    }
}

/// How often a shown thread's pull request is looked up again.
private let pullRefreshEvery: Duration = .seconds(120)

/// A task's thread in the chat's own form, the desktop's `ThreadChat`: the user's messages and the thread's replies as
/// the chat's bubbles, what it put in the bot's chat (a card to answer, a file, an artifact) as the chat's own rows,
/// what it was told folded on top, and while it works the chat's working line with its steps and, over the composer,
/// what its agent runs in the background. On top: Back, the bot (a thread without a bot: its agent) and the title over how
/// it stands (a tap opens its brief and what was added to it, `TaskWordsSheet`), its pull request (a tap opens it), and one
/// capsule with Try again after a failure, the ring of its plan's usage (a tap opens Usage), and ⋯ (Rename, Open chat,
/// Details, Stop, copy, Drop). Under it: the chat's composer writing to the thread, with the agent it runs on and where it
/// works; for a routine's run or another bot's request, why it is read only, and Stop while it runs. A plan thread
/// (`WorkTask.isPlan`) says `Planning · read only` under its title, has its plan in the capsule (`v3`, the sheet
/// `PlanSheet`), the chat's last messages it opened with folded over its topic, and its start card in its own transcript;
/// under the bar a plan lists the threads started from it, and a thread started from a plan names it, each a tap away.
struct ThreadChatView: View {
    let botId: String
    /// The task as its row had it; the bot's own copy is shown while it carries one.
    let task: WorkTask
    /// Details opens the bot's details over it; off where it is pushed inside those details.
    var showsDetails = true
    /// Goes to its bot's chat; nil over that chat, and in the bot's details.
    var openChat: ((WorkTask) -> Void)?
    @Environment(BotStore.self) private var model
    /// The thread's transcript as the computer has it; nil while it loads.
    @State private var fetched: [Entry]?
    @State private var error: String?
    @State private var attempt = 0
    @State private var confirmingStop = false
    /// The message of the user's a rewind waits to be confirmed for.
    @State private var rewinding: RewindTarget?
    @State private var question: WorkQuestion?
    @State private var showingUsage = false
    /// Its brief and what was added to it, from a tap on its title.
    @State private var showingWords = false
    @State private var renaming: ThreadRename?
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss
    @State private var following = true
    @State private var toldOpen = false
    /// "From the chat", over a plan thread's topic.
    @State private var contextOpen = false
    /// The plan shown in its sheet.
    @State private var plan: PlanTarget?
    /// A thread a plan link pushed over this one.
    @State private var linked: WorkTask?
    @State private var details: DetailsRequest?
    @State private var artifact: ArtifactTarget?
    @State private var pushedChat: PushedChat?
    @State private var viewingImage: ImageViewing?
    @State private var previewing: FilePreviewing?
    /// The text open for selecting a part of it.
    @State private var selectingText: TextSelecting?
    /// What the last look at its pull request answered (`refreshThreadPr`), with the task's own `pr` when asked.
    @State private var shownPull: (answer: ShownPull, asked: PullRequest?)?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// What reads the transcript again: Try again, a thread taking the task, the task ending, and the link coming back
    /// (its catch-up carries no thread entries).
    private struct Load: Hashable {
        var attempt: Int
        var thread: String?
        var live: Bool
        var online: Bool
    }

    var body: some View {
        let task = current
        let live = task.status.isLive
        let entries = (fetched ?? []).mergingThreadEntries(task.thread.map(model.transcript) ?? [])
        let transcript = entries.threadTranscript
        ConversationList(rows: rows(transcript, steps: Entry.workingSteps(entries), of: task), following: $following)
            .background(Palette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { footer(task, queued: transcript.queue(working: live)) }
            .environment(\.workThread, task.workThread(of: botId))
            .safeAreaInset(edge: .top, spacing: 0) { planLinks(task) }
            .threadBar(pr: pull(of: task)) { header(task) } trailing: { barActions(task) }
            .takesGrabberTaps()
            .task(id: Load(attempt: attempt, thread: task.thread, live: live, online: model.connection == .online)) { await load(task.thread) }
            // Its pull request is looked up again as it shows, and every two minutes while it does.
            .task(id: task.thread) {
                guard let thread = task.thread else { return }
                while !Task.isCancelled {
                    let asked = carriedPull
                    if let answer = await model.refreshThreadPr(botId, thread: thread), !Task.isCancelled {
                        shownPull = (answer, asked)
                    }
                    try? await Task.sleep(for: pullRefreshEvery)
                }
            }
            // Seen while on screen, as a chat is read: its white or red dot goes on every device.
            .readingConversation(task.thread)
            .readsInstalledSkills()
            // The card it waits on is the bot's chat's, maybe further back than the pages loaded: read back to it. A
            // plan's start card is in its own transcript.
            .task(id: task.status == .needsYou) { if task.status == .needsYou, !task.isPlan { _ = await model.card(for: task, in: botId) } }
            .stopWorkDialog(isPresented: $confirmingStop) { model.stopWork(botId, task: task.id) }
            .workQuestion($question)
            .codyncSheet(isPresented: $showingUsage) { ThreadUsageSheet(botId: botId, task: task) }
            .codyncSheet(isPresented: $showingWords) { TaskWordsSheet(botId: botId, task: task) }
            .codyncSheet(item: $plan) { PlanSheet(botId: botId, target: $0) }
            // A pushed destination doesn't inherit this view's environment objects: the store goes along (as
            // `threadChat` gives it), and the tab bar stays hidden.
            .navigationDestination(item: $linked) {
                ThreadChatView(botId: botId, task: $0, showsDetails: showsDetails, openChat: openChat)
                    .environment(model)
                    .toolbar(.hidden, for: .tabBar)
            }
            .threadRename($renaming)
            .imageViewer($viewingImage)
            .textSelecting($selectingText)
            .filePreviewer($previewing)
            .rewindDialog($rewinding)
            .fileExportSheet(model, botId: botId, active: details == nil && viewingImage == nil && previewing == nil)
            .codyncSheet(item: $artifact) { ArtifactView(target: $0) }
            .conversationDestination($pushedChat, model: model, overChat: false)
            .codyncSheet(item: $details) { request in
                BotDetailsView(botId: botId, request: request) { picked in
                    details = nil
                    artifact = picked
                }
            }
            .tracked(.screenViewed(.thread))
    }

    private var bot: Bot? { model.bot(botId) }

    /// Its pull request: what the last look answered while the task's own `pr` is still what it was when asked (so a
    /// late answer never replaces a newer one; an older thread, past `work`, gets it only so), else the task's.
    private func pull(of task: WorkTask) -> PullRequest? {
        guard let shownPull, shownPull.asked == task.pr else { return task.pr }
        return shownPull.answer.pr
    }

    /// The task's own `pr` as the bot carries it now.
    private var carriedPull: PullRequest? { current.pr }

    /// The task as it reads now: the bot's own copy while its `work` carries it, else its older thread as paged (which a
    /// rename names), else as the page was opened with.
    private var current: WorkTask {
        model.bot(botId)?.work.first { $0.id == task.id } ?? model.olderThreads.task(task.id, of: botId) ?? task
    }

    /// The bar's right side, in one capsule: Try again once it failed or was stopped, the ring of how much of its plan
    /// its account has used (when the computer reads that plan; a tap opens every window and its context), and ⋯ with
    /// the rest of what can be done to it.
    @ViewBuilder private func barActions(_ task: WorkTask) -> some View {
        if let bot, let quick = WorkSections(bot.work).quickAction(for: task, maxThreads: bot.maxThreads) {
            Button(L10n.tr(quick.title), systemImage: quick.symbol) { act(quick, on: task) }
                .disabled(model.isOffline)
                .accessibilityIdentifier("thread-quick-action")
        }
        if task.isPlan, let doc = task.planDoc {
            PlanButton(doc: doc) { plan = PlanTarget(taskId: task.id) }
        }
        if let plan = task.plan {
            Button { showingUsage = true } label: { UsageRing(plan: plan) }
                .accessibilityIdentifier("thread-usage")
        }
        DropdownMenu(items: { menu(task) }) {
            Label(L10n.tr("More"), systemImage: "ellipsis")
        }
        .accessibilityIdentifier("thread-more")
    }

    /// Its ⋯ (`ThreadMenu`), without what the page shows already: the thread itself.
    private func menu(_ task: WorkTask) -> [MenuItem] {
        guard let bot else { return [] }
        return ThreadMenu(
            task: task, bot: bot, home: model.hello?.home ?? "", enabled: !model.isOffline,
            routineRunsTalk: model.routineRunsTalk,
            openChat: openChat.map { open in { open(task) } },
            details: showsDetails ? { details = DetailsRequest() } : nil,
            rename: model.renamesThreads ? { renaming = ThreadRename(store: model, botId: botId, task: task) } : nil,
            openPull: { openURL.open($0.url, as: .pullRequest) },
            act: { act($0, on: task) },
            switchBack: model.switchBack(of: task, botId: botId)
        ).items
    }

    private func act(_ action: WorkAction, on task: WorkTask) {
        guard let bot else { return }
        // The usage guard's setting is the bot's Settings, over the thread.
        model.run(action, on: task, of: bot, ask: { question = $0 }, settings: { if showsDetails { details = DetailsRequest(tab: .settings) } })
        // Dropped, the task is gone from the box: nothing is left to show here.
        if action == .drop { dismiss() }
    }

    /// The bot (a thread without a bot: its agent) and the title over how it stands, between Back and the actions.
    private func header(_ task: WorkTask) -> some View {
        FacedTitle { face(task) } words: { words(task) }
        // As the chat's bar: its height is the system's, so its words keep one size.
        .fixedTextSize()
        // The title is the button; the rest of the bar's middle opens it too.
        .contentShape(Rectangle())
        .onTapGesture { showingWords = true }
    }

    @ViewBuilder private func face(_ task: WorkTask) -> some View {
        if let bot {
            if bot.plain {
                AgentIcon(registry: model.agentRegistry(task.agent(of: bot) ?? bot.backend), size: 18)
            } else {
                CharacterAvatar(bot: bot, size: 22, animated: false)
            }
        }
    }

    private func words(_ task: WorkTask) -> some View {
        VStack(alignment: .leading, spacing: Space.s2) {
            Button { showingWords = true } label: {
                Text(task.title)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(.isHeader)
            .accessibilityHint(L10n.tr("Details"))
            .accessibilityIdentifier("thread-title")
            if task.isPlan {
                PlanReadOnlyLine(task: task)
            } else {
                // Where it works sits in the composer's row; a thread without one says it here.
                ThreadStatusLine(task: task, showsWhere: !takesMessages(task))
            }
        }
    }

    private func takesMessages(_ task: WorkTask) -> Bool { task.talk && task.thread != nil }

    /// Under the bar: a plan's working threads, or the plan a working thread started from.
    @ViewBuilder private func planLinks(_ task: WorkTask) -> some View {
        let links = model.planLinks(task, of: botId)
        if !links.isEmpty {
            PlanLinkLines(links: links) { task in
                // Pushed over this thread, so Back returns here.
                Analytics.shared.capture(.planLinkOpened(task.isPlan ? .plan : .working, stacked: true))
                linked = task
            }
                .background(Palette.background)
                .transition(.opacity)
        }
    }

    /// One of the user's own messages in a thread they can write to, on a computer that rewinds.
    private func rewindable(_ e: Entry) -> Bool {
        e.botId != botId && e.isRewindable && takesMessages(current) && model.rewinds
    }

    /// The thread's chat rows (`ChatItem.thread`) with the state above them and the working line under them.
    private func rows(_ transcript: ThreadTranscript, steps: [Entry], of task: WorkTask) -> [ConversationRow] {
        let live = task.status.isLive
        let items = ChatItem.thread(transcript, chat: model.messages(botId), threadId: task.thread, cardId: task.card?.id, working: live)
        var rows: [ConversationRow] = []
        if error != nil || fetched == nil || items.isEmpty {
            rows.append(ConversationRow("state") { state.frame(maxWidth: .infinity).padding(.vertical, Space.s14) })
        }
        rows += items.map { item in
            ConversationRow(item.id, isUserMessage: item.isUserMessage && !item.isToldToThread) { row(item, told: transcript.told) }
        }
        // Offline, "working" is only what the computer last said; don't show it as live.
        if live, !model.isOffline, let bot {
            rows.append(ConversationRow("working", isStatus: true) {
                WorkingIndicator(now: WorkingNow(working(bot, task)), steps: steps)
                    .id(task.activeSince)
                    .padding(.top, Space.s6)
            })
        }
        return rows
    }

    /// The bot as the working line reads it, with the thread's own activity (what it does between turns, when its
    /// host says) and how long that has run.
    private func working(_ bot: Bot, _ task: WorkTask) -> Bot {
        var bot = bot
        bot.status = task.status == .needsYou ? "needsYou" : "working"
        bot.activity = task.phaseWords ?? task.activity
        bot.startedAt = task.activeSince
        return bot
    }

    @ViewBuilder private func row(_ item: ChatItem, told: Entry?) -> some View {
        switch item.kind {
        case .separator(let date):
            TimeSeparator(date: date)
        case .requests(let entries):
            RequestRun(entries: entries, hostName: model.hostName)
                .padding(.top, Space.s4)
        case .conversation(let e, let link):
            ConversationCapsuleRow(owner: botId, link: link, anchor: e.data.conversationAnchor) { pushedChat = $0 }
        case .talks(let entries):
            MoreRounds(owner: botId, entries: entries) { pushedChat = $0 }
        case .routineRuns, .steps:
            // Routine lines are written in the bot's chat alone.
            EmptyView()
        case .entry(let e, let groupStart):
            if e.id == told?.id {
                ToldFold(entry: e, isExpanded: $toldOpen)
            } else if e.isToldToThread, e.botId != botId {
                // Told again later (a task picked up): a quoted block where it happened, not something the user typed.
                ToldText(entry: e)
                    .padding(.leading, Space.s12)
                    .overlay(alignment: .leading) { Capsule().fill(Palette.tertiary).frame(width: 2) }
                    .padding(.vertical, Space.s8)
            } else {
                VStack(spacing: 0) {
                    // A plan thread opened from the chat: the messages it opened with, folded over its topic.
                    if let context = e.data.planContext, !context.isEmpty {
                        PlanContextFold(text: context, isExpanded: $contextOpen)
                    }
                    // What the thread put in the bot's chat is that chat's entry, answered and opened here as there.
                    ChatRow(entry: e, groupStart: groupStart, chat: bot,
                            selectText: { selectingText = TextSelecting(text: e.data.sentText() ?? "") },
                            rewind: rewindable(e) ? { rewinding = RewindTarget(entry: e, thread: current.workThread(of: botId)) } : nil,
                            openSettings: showsDetails && bot?.plain != true ? { details = DetailsRequest(tab: .settings) } : nil,
                            openArtifact: { artifact = ArtifactTarget(botId: botId, id: $0.id, title: $0.title) },
                            openPlanVersion: { plan = PlanTarget(taskId: current.id, version: $0) })
                }
            }
        }
    }

    @ViewBuilder private var state: some View {
        if let error {
            VStack(spacing: Space.s8) {
                Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
                Button(L10n.tr("Try again")) { attempt += 1 }
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(Palette.text)
                    .buttonStyle(PressScale())
            }
        } else if fetched == nil {
            Spinner(size: 14).accessibilityLabel(L10n.tr("Loading"))
        } else {
            Text(L10n.tr("Nothing yet.")).font(.footnote).foregroundStyle(Palette.tertiary)
        }
    }

    /// Over the composer, what its agent runs in the background; then the composer for a task that takes messages
    /// (its Stop stops the thread, asking first); for a routine's run or another bot's request, why it doesn't, with
    /// Stop while it runs.
    @ViewBuilder private func footer(_ task: WorkTask, queued: [Entry]) -> some View {
        VStack(spacing: Space.s6) {
            if let label = task.backgroundLabel() {
                BackgroundCapsule(label: label)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            BrowserCapsuleSlot(id: task.thread ?? "", name: model.bot(botId)?.name ?? "") { composer(task, queued: queued) }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: task.background.isEmpty)
    }

    @ViewBuilder private func composer(_ task: WorkTask, queued: [Entry]) -> some View {
        if takesMessages(task) {
            Composer(botId: botId, replyingTo: .constant(nil), queued: queued, stopThread: { confirmingStop = true })
                .disabled(model.isOffline)
        } else if let line = task.readOnlyLine(routineRunsTalk: model.routineRunsTalk) {
            HStack(spacing: Space.s8) {
                Text(L10n.tr(line)).font(.footnote).foregroundStyle(Palette.tertiary)
                if task.status.isLive {
                    IconButton("Stop", systemImage: "stop.fill") { confirmingStop = true }
                        .disabled(model.isOffline)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, Space.s10)
            .background(Palette.background)
        }
    }

    private func load(_ thread: String?) async {
        error = nil
        guard let thread else {
            fetched = []
            return
        }
        do {
            fetched = try await model.fetchThreadEntries(botId, thread: thread)
        } catch is CancellationError {
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Under the title: the status and how long, then (`showsWhere`) where the thread works. On a narrow phone the time goes
/// first, then the word: its mark says it too.
private struct ThreadStatusLine: View {
    let task: WorkTask
    let showsWhere: Bool

    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(spacing: Space.s12) {
            ViewThatFits(in: .horizontal) {
                status {
                    word
                    WorkElapsed(task: task)
                }
                status { word }
                status { EmptyView() }
            }
            .layoutPriority(1)
            if let started = task.startedByLine() {
                Text(started).font(.footnote).foregroundStyle(Palette.tertiary).lineLimit(1)
            }
            if let group = task.groupLine(conversation: task.group.flatMap { model.bot($0.id) }?.isConversation == true) {
                Text(group).font(.footnote).foregroundStyle(Palette.tertiary).lineLimit(1)
            }
            if showsWhere { WhereCopy(task: task) }
        }
    }

    private var word: some View {
        Text(L10n.tr(task.status.word)).font(.footnote).foregroundStyle(Palette.secondary)
    }

    private func status(@ViewBuilder _ words: () -> some View) -> some View {
        HStack(spacing: Space.s6) {
            WorkMark(status: task.status)
            words()
        }
        .lineLimit(1)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("thread-status")
    }
}

/// What a thread runs on, in its composer's row: the agent, or where the computer can switch it its model
/// (`ThreadModelChip`). Where it works is the ⋯ menu's (`ThreadMenu`), which a narrow row has no room for.
struct ThreadComposerChips: View {
    let bot: Bot
    let task: WorkTask
    @Environment(BotStore.self) private var model

    var body: some View {
        let agent = task.agent(of: bot) ?? bot.backend
        HStack(spacing: Space.s8) {
            // A thread on a fallback's default model names none: the chip shows Default.
            if model.switchesThreadModels {
                ThreadModelChip(botId: bot.id, task: task, agent: agent)
            } else {
                HStack(spacing: Space.s6) {
                    AgentIcon(registry: model.agentRegistry(agent), size: 14)
                    Text(model.backendName(agent)).font(.footnote).lineLimit(1)
                }
                .foregroundStyle(Palette.secondary)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// Where a thread works; a tap copies the whole path.
private struct WhereCopy: View {
    let task: WorkTask
    @Environment(BotStore.self) private var model
    @State private var copied = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if let place = task.whereLine(home: model.hello?.home ?? "") {
            if let path = place.path {
                Button {
                    Pasteboard.copy(path)
                    withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { copied = true }
                } label: {
                    if copied {
                        Label(L10n.tr("Path copied"), systemImage: "checkmark").font(.footnote).foregroundStyle(Palette.tertiary)
                    } else {
                        WhereLabel(place: place)
                    }
                }
                .buttonStyle(PressScale())
                .accessibilityHint(L10n.tr("Copy path"))
                .accessibilityIdentifier("thread-where")
                // The words give the place back after a moment.
                .task(id: copied) {
                    guard copied, (try? await Task.sleep(for: .seconds(1.5))) != nil else { return }
                    withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { copied = false }
                }
            } else {
                WhereLabel(place: place)
            }
        }
    }
}

/// What the host told the thread, folded on top of it.
private struct ToldFold: View {
    let entry: Entry
    @Binding var isExpanded: Bool

    var body: some View {
        Disclosure(isExpanded: $isExpanded) {
            ToldText(entry: entry).transition(.opacity)
        } label: {
            Text(L10n.tr("What it was told")).font(.footnote.weight(.medium)).foregroundStyle(Palette.secondary)
        }
        .padding(.vertical, Space.s6)
    }
}

/// Whose words a quote is (`Entry.toldLine`): on one line where it fits, else what follows the source goes under it, whole.
private struct ToldSource: View {
    let line: [String]

    var body: some View {
        if let who = line.first {
            let rest = line.dropFirst().map { "· \($0)" }.joined(separator: " ")
            HStack(alignment: .firstTextBaseline, spacing: Space.s4) {
                Image(systemName: "arrow.turn.down.right")
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Space.s4) { words(who, rest) }
                    VStack(alignment: .leading, spacing: Space.s2) { words(who, rest) }
                }
            }
            .font(.caption)
            .foregroundStyle(Palette.tertiary)
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder private func words(_ who: String, _ rest: String) -> some View {
        Text(who).lineLimit(1)
        if !rest.isEmpty { Text(rest) }
    }
}

/// Words the thread was told: quiet, and not a bubble, since the user didn't type them.
private struct ToldText: View {
    let entry: Entry

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            ToldSource(line: entry.toldLine)
            Text(entry.data.text ?? "")
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .copyActions(entry.data.text ?? "")
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension ChatItem {
    /// A thread's rows in the chat's form (the desktop's `buildChat`, Android `threadChatItems`): what it was told
    /// first, then its own entries with what it (`threadId`) put in the bot's `chat` where it came, the card it waits on
    /// (`cardId`, its task's) last. Its steps are no rows (they show in the working line), nor, while it is `working`,
    /// the user's messages that wait above the composer.
    static func thread(_ transcript: ThreadTranscript, chat: [Entry], threadId: String?, cardId: String?, working: Bool) -> [ChatItem] {
        let own = transcript.hidingQueue(working: working)
        let shown = threadId.map { own.sharing(chat, of: $0) } ?? own
        return build((transcript.told.map { [$0] } ?? []) + shown.withLast(own.waitingCard(chat: shown, cardId: cardId)))
    }

    /// What the host told the thread, which the user didn't type.
    var isToldToThread: Bool {
        if case let .entry(entry, _) = kind { entry.isToldToThread } else { false }
    }
}
