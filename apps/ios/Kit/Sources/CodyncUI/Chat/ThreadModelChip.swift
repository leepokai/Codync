import CodyncKit
import SwiftUI

/// What a thread runs on, in its composer's row, where the computer can switch it (`threadModel`): the agent's logo and
/// the thread's model. It opens the model panel on the thread's agent and login, as a bot's chat's `ModelChip` does on
/// the bot's: its title menu lists the installed agents' signed-in logins (`threadAgent`; an older host keeps the
/// thread's own), so another agent, or another login of the same one, is picked there. A pick is sent a moment after
/// it's made (`setThreadModel`) and changes only this thread. Another agent starts on its default model; another login
/// of the same agent keeps the model.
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
            ChipLabel {
                AgentIcon(registry: store.agentRegistry(agent), size: 14)
                Text(saved.model.id ?? L10n.tr("Default"))
            }
        }
        .buttonStyle(PressScale())
        // Switching needs the computer, as a bot's model chip does.
        .disabled(store.connection != .online)
        .accessibilityLabel(L10n.tr("Model"))
        .accessibilityIdentifier("thread-model")
        .codyncSheet(isPresented: $open) {
            ModelPanel(backend: draft.login.backend, loginProfile: draft.login.loginProfile,
                       model: $draft.model.id, options: $draft.model.options,
                       seats: seats, pickSeat: { draft.pick($0) },
                       notes: notes)
        }
        // A switch made elsewhere (another device) shows here unless one is being picked.
        .onChange(of: saved) { _, fresh in
            if fresh == sent { sent = nil }
            if !open, sent == nil { draft = fresh }
        }
        .task(id: draft) { await autosave(draft) }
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

/// What a thread runs on as its model chip picks it: the agent and login, and the model with its settings.
struct ThreadPick: Hashable {
    var login: AgentLogin
    var model: ThreadSetup.Model

    /// `task`'s thread as its row says, on `agent`.
    init(_ task: WorkTask, agent: String) {
        login = AgentLogin(backend: agent, loginProfile: task.loginProfile)
        model = task.model ?? ThreadSetup.Model(id: nil)
    }

    /// On `login`: another login of the same agent keeps the model, another agent starts on its default one.
    mutating func pick(_ login: AgentLogin) {
        if login.backend != self.login.backend { model = ThreadSetup.Model(id: nil) }
        self.login = login
    }
}
