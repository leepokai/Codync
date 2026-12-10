import CodyncKit
import SwiftUI

/// What a thread runs on, in its composer's row, where the computer can switch it (`threadModel`): the agent's logo and
/// the thread's model. It opens the model panel on the thread's agent and login, as a bot's chat's `ModelChip` does on
/// the bot's: its title menu lists the installed agents' signed-in logins (`threadAgent`; an older host keeps the
/// thread's own), so another agent, or another login of the same one, is picked there. A pick is sent a moment after
/// it's made (`setThreadModel`), changes only this thread and becomes the head of its chain. Another agent starts on its
/// default model; another login of the same agent keeps the model. On a fallback the chip shows that step with ↪ (a dot
/// once the head recovered) and the panel opens on a status row with Switch back; a thread on its own pick offers
/// Follow the bot there (`hello.threadFollow`).
struct ThreadModelChip: View {
    let botId: String
    let task: WorkTask
    let agent: String
    @Environment(BotStore.self) private var store
    @State private var open = false
    @State private var draft: ThreadPick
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
    }

    private var saved: ThreadPick { ThreadPick(task, agent: agent) }

    /// The logins the panel offers: every ready one where the host switches agents, else the thread's own.
    private var seats: [LoginSeat] {
        let ready = store.readySeats(on: draft.login)
        return store.switchesThreadAgents ? ready : ready.filter { $0.login == draft.login }
    }

    var body: some View {
        Button { open = true } label: {
            RunChipLabel(registry: store.agentRegistry(agent), account: store.accountName(saved.login),
                         model: saved.model.id ?? L10n.tr("Default"), run: task.fallbackRun)
        }
        .buttonStyle(PressScale())
        // Switching needs the computer, as a bot's model chip does.
        .disabled(store.connection != .online)
        .accessibilityLabel(L10n.tr("Model"))
        .accessibilityIdentifier("thread-model")
        .codyncSheet(isPresented: $open) {
            ModelPanel(backend: draft.login.backend, loginProfile: draft.login.loginProfile,
                       model: $draft.model.id, options: $draft.model.options, mode: permissions.map { .constant($0.mode) },
                       seats: seats, pickSeat: { draft.pick($0) },
                       notes: notes, status: status, resting: store.bots[botId]?.resting ?? [], readOnly: task.isPlan,
                       locked: permissions.map(\.note))
        }
        // A switch made elsewhere (a fallback, Switch back, another device) shows here unless one is being picked.
        .onChange(of: saved) { base, fresh in
            if fresh == sent { sent = nil }
            if sent == nil, draft == base || !open { draft = fresh }
        }
        .task(id: draft) { await autosave(draft) }
    }

    /// Its permissions as it works in them (on another agent, that agent's stand-in), shown as they are, not for a plan
    /// thread, which reads Read only.
    private var permissions: WorkTask.Permissions? { task.isPlan ? nil : task.permissions }

    /// On a fallback: why, and Switch back; on the thread's own pick: Follow the bot.
    private var status: RunStatusRow? {
        let follow: (() -> Void)? = task.pinned && store.followsBot && !store.isOffline
            ? { store.followBot(botId, taskId: task.id) } : nil
        if let run = task.fallbackRun {
            var row = store.runStatus(run, offline: store.isOffline) { store.switchBack(botId, taskId: task.id) }
            row.follow = follow
            return row
        }
        guard task.pinned else { return nil }
        return RunStatusRow(text: L10n.tr("Picked for this thread"), follow: follow)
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
        let save = Task {
            do {
                let login = draft.login == base.login ? nil : draft.login
                try await store.setThreadModel(botId: botId, taskId: task.id, model: draft.model, login: login)
                saveError = nil
            } catch {
                sent = nil
                if open { saveError = error.localizedDescription } else { store.lastError = error.localizedDescription }
            }
        }
        saving = save
        await save.value
    }
}

extension WorkTask.Permissions {
    /// Under a thread's permissions in its model panel: where they come from, and where they change.
    var note: String {
        own ? "Set when this thread started." : "Threads follow their bot's permissions. Change them in the bot's Settings."
    }
}
