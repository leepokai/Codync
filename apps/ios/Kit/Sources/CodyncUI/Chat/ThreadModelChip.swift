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
        .onChange(of: saved) { _, fresh in if !open { draft = fresh } }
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
        guard !Task.isCancelled, draft != saved else { return }
        do {
            try await store.setThreadModel(botId: botId, taskId: task.id, model: draft)
            saveError = nil
        } catch {
            if open { saveError = error.localizedDescription } else { store.lastError = error.localizedDescription }
        }
    }
}
