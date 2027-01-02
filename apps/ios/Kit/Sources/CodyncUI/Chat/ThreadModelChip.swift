import CodyncKit
import SwiftUI

/// What a thread runs on, in its composer's row, where the computer can switch it (`threadModel`): the agent's logo and
/// the thread's model. It opens the model panel on the thread's agent and login, as a bot's chat's `ModelChip` does on
/// the bot's: its title menu lists the installed agents' signed-in logins (`threadAgent`; an older host keeps the
/// thread's own), so another agent, or another login of the same one, is picked there. A pick is sent a moment after
/// it's made (`setThreadModel`), changes only this thread and becomes the head of its chain. Another agent or
/// login shows its models first, and is switched to with the one picked. On a fallback the chip shows that step with ↪ (a dot
/// once the head recovered) and the panel opens on a status row with Switch back; a thread on its own pick offers
/// Follow the bot there (`hello.threadFollow`). The panel's footer holds the thread's permissions, Fast mode and
/// compaction, the same controls as a bot chat's (`setThreadOptions`, `hello.threadOptions`; an older host shows
/// none): with Thread settings off a change is the thread's own, on it goes to Thread settings. A thread that keeps
/// any of its own offers Use the bot's settings. A plan thread's permissions read Read only.
struct ThreadModelChip: View {
    let botId: String
    let task: WorkTask
    let agent: String
    @Environment(BotStore.self) private var store
    @State private var open = false
    @State private var draft: ThreadPick
    /// The footer as changed here, saved like `draft`.
    @State private var options: ThreadOptions
    /// The footer sent last, until the thread's row shows it.
    @State private var sentOptions: ThreadOptions?
    @State private var saveError: String?
    /// The pick sent last, until the thread's row shows it: what the next pick is weighed against, so going back to
    /// what the row still names is sent too.
    @State private var sent: ThreadPick?
    /// The save sent last: awaited before the next one is weighed, so saves reach the host in the order picked.
    @State private var saving: Task<Void, Never>?

    init(botId: String, task: WorkTask, agent: String) {
        self.botId = botId
        self.task = task
        self.agent = agent
        _draft = State(initialValue: ThreadPick(task, agent: agent))
        _options = State(initialValue: ThreadOptions(task))
    }

    private var saved: ThreadPick { ThreadPick(task, agent: agent) }
    private var savedOptions: ThreadOptions { ThreadOptions(task) }
    private var bot: Bot? { store.bot(botId) }

    /// The logins the panel offers: every ready one where the host switches agents, else the thread's own.
    private var seats: [LoginSeat] {
        let ready = store.readySeats(on: draft.login)
        return store.switchesThreadAgents ? ready : ready.filter { $0.login == draft.login }
    }

    var body: some View {
        Button { open = true } label: {
            RunChipLabel(registry: store.agentRegistry(agent), account: store.accountName(saved.login),
                         model: store.chipName(saved), run: task.fallbackRun,
                         waits: task.permissions?.waits.map { WaitingMode.line($0, catalog: store.models(for: saved.login)) })
        }
        .buttonStyle(PressScale())
        .readsModelName(of: saved, from: store)
        // Switching needs the computer, as a bot's model chip does.
        .disabled(store.connection != .online)
        .accessibilityLabel(L10n.tr("Model"))
        .accessibilityIdentifier("thread-model")
        .codyncSheet(isPresented: $open) {
            ModelPanel(backend: draft.login.backend, loginProfile: draft.login.loginProfile,
                       model: $draft.model.id, options: $draft.model.options, fast: fast, bot: bot, mode: mode, waiting: waiting,
                       compaction: compaction, seats: seats, pickModel: { draft = ThreadPick(login: $0, model: $1) },
                       notes: notes, status: status, resting: bot?.resting ?? [], readOnly: task.isPlan,
                       scopeBotId: task.thread ?? botId)
        }
        .opensForBox($open)
        // A switch made elsewhere (a fallback, Switch back, another device) shows here unless one is being picked.
        .onChange(of: saved) { base, fresh in
            if fresh == sent { sent = nil }
            if sent == nil, draft == base || !open { draft = fresh }
        }
        .onChange(of: savedOptions) { base, fresh in
            if fresh == sentOptions { sentOptions = nil }
            if sentOptions == nil, options == base || !open { options = fresh }
        }
        .task(id: draft) { await autosave(draft) }
        .task(id: options) { await autosave(options) }
    }

    /// The footer changes here from a host that has it, never in a plan thread (Read only).
    private var changesOptions: Bool { store.changesThreadOptions && !task.isPlan }

    /// Its permissions as it works in them (on another agent, that agent's stand-in): one that waits for its next turn
    /// isn't shown as in effect.
    private var mode: Binding<String?>? {
        guard changesOptions, let permissions = task.permissions else { return nil }
        return Binding(get: { options.mode == permissions.picked ? permissions.mode : options.mode }, set: { options.mode = $0 })
    }

    private var waiting: WaitingMode? {
        guard changesOptions, let waits = task.permissions?.waits else { return nil }
        return WaitingMode(waits: waits) { store.applyModeNow(botId, taskId: task.id) }
    }

    /// Shown where the agent offers it or it is on (`ModelPanel`).
    private var fast: Binding<Bool>? {
        guard changesOptions else { return nil }
        return Binding(get: { options.fastMode ?? false }, set: { options.fastMode = $0 })
    }

    /// Where the bot's chat is summarized by Codync, its threads' are too.
    private var compaction: Binding<CompactionThreshold>? {
        guard changesOptions, bot?.compaction != nil else { return nil }
        return Binding(get: { options.compaction ?? .off }, set: { options.compaction = $0 })
    }

    /// On a fallback: why, and Switch back; on the thread's own pick: Follow the bot; on settings of its own: Use the
    /// bot's settings.
    private var status: RunStatusRow? {
        let follow: (() -> Void)? = task.pinned && store.followsBot && !store.isOffline
            ? { store.followBot(botId, taskId: task.id) } : nil
        let ownSettings = changesOptions && task.permissions?.own == true
        let useBot: (() -> Void)? = ownSettings && !store.isOffline ? { store.useBotSettings(botId, taskId: task.id) } : nil
        if let run = task.fallbackRun {
            var row = store.runStatus(run, offline: store.isOffline) { store.switchBack(botId, taskId: task.id) }
            row.follow = follow
            row.useBot = useBot
            return row
        }
        if task.pinned { return RunStatusRow(text: L10n.tr("Picked for this thread"), follow: follow, useBot: useBot) }
        guard ownSettings else { return nil }
        return RunStatusRow(text: L10n.tr("Settings picked for this thread"), useBot: useBot)
    }

    private var notes: [(text: String, tone: Color)] {
        var notes: [(text: String, tone: Color)] = [
            (L10n.tr("Changing the model starts a new agent session. Chat history is kept."), Palette.secondary),
        ]
        if let saveError { notes.append((L10n.tr(saveError), Palette.danger)) }
        return notes
    }

    private func autosave(_ draft: ThreadPick) async {
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        let base = sent ?? saved
        guard !Task.isCancelled, draft != base else { return }
        sent = draft
        let login = draft.login == base.login ? nil : draft.login
        await save { try await store.setThreadModel(botId: botId, taskId: task.id, model: draft.model, login: login) } failed: { sent = nil }
    }

    /// Sends what of the footer changed since the row (or the last send) said, as `autosave(_: ThreadPick)` does.
    private func autosave(_ options: ThreadOptions) async {
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        guard !Task.isCancelled, let changes = options.changes(from: sentOptions ?? savedOptions) else { return }
        sentOptions = options
        await save { try await store.setThreadOptions(botId: botId, taskId: task.id, changes) } failed: { sentOptions = nil }
    }

    /// Runs `op` as the save sent last, which the next one awaits; a failure shows in the panel, or the app once it's closed.
    private func save(_ op: @escaping @MainActor () async throws -> Void, failed: @escaping @MainActor () -> Void) async {
        let save = Task {
            do {
                try await op()
                saveError = nil
            } catch {
                failed()
                if open { saveError = error.localizedDescription } else { store.lastError = error.localizedDescription }
            }
        }
        saving = save
        await save.value
    }
}
