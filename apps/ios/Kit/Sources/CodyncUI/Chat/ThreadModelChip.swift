import CodyncKit
import SwiftUI

/// What a thread runs on, in its composer's row, where the computer can switch it (`threadModel`): the agent's logo and
/// the thread's model. It opens the model panel on the thread's agent and login, as a bot's chat's `ModelChip` does on
/// the bot's; a pick is sent a moment after it's made (`setThreadModel`) and changes only this thread. Its agent and
/// login stay: a thread keeps the one it started on.
struct ThreadModelChip: View {
    let botId: String
    let task: WorkTask
    let agent: String
    @Environment(BotStore.self) private var store
    @State private var open = false
    @State private var draft: ThreadSetup.Model
    @State private var saveError: String?
    /// The pick sent last, until the thread's row shows it: what the next pick is weighed against, so going back to
    /// the model the row still names is sent too.
    @State private var sent: ThreadSetup.Model?
    /// The save sent last: awaited before the next one is weighed, so saves reach the host in the order picked.
    @State private var saving: Task<Void, Never>?

    init(botId: String, task: WorkTask, agent: String) {
        self.botId = botId
        self.task = task
        self.agent = agent
        _draft = State(initialValue: Self.saved(task))
    }

    private var login: AgentLogin { AgentLogin(backend: agent, loginProfile: task.loginProfile) }
    private var saved: ThreadSetup.Model { Self.saved(task) }

    /// The model `task`'s thread runs on as its row says.
    private static func saved(_ task: WorkTask) -> ThreadSetup.Model { task.model ?? ThreadSetup.Model(id: nil) }

    var body: some View {
        Button { open = true } label: {
            ChipLabel {
                AgentIcon(registry: store.agentRegistry(agent), size: 14)
                Text(saved.id ?? L10n.tr("Default"))
            }
        }
        .buttonStyle(PressScale())
        // Switching needs the computer, as a bot's model chip does.
        .disabled(store.connection != .online)
        .accessibilityLabel(L10n.tr("Model"))
        .accessibilityIdentifier("thread-model")
        .codyncSheet(isPresented: $open) {
            ModelPanel(backend: agent, loginProfile: task.loginProfile,
                       model: $draft.id, options: $draft.options,
                       seats: store.readySeats(on: login).filter { $0.login == login }, pickSeat: { _ in },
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

    private func autosave(_ draft: ThreadSetup.Model) async {
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        guard !Task.isCancelled, draft != (sent ?? saved) else { return }
        sent = draft
        let save = Task {
            do {
                try await store.setThreadModel(botId: botId, taskId: task.id, model: draft)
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
