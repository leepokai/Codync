import CodyncKit
import SwiftUI

/// The page a thread starts from, pushed over the Threads list: the desktop's `ThreadStart`, a chat nothing was said
/// in yet. In the middle who it's with (the bot's avatar, or without a bot the agent's logo) and "New thread with …";
/// at its end the chat's composer, and over that what the desktop's box has in its row: who it is with (`NewThreadWho`), where it
/// works (`NewThreadWhere`) and what it runs on (`NewThreadModel`), each as the last thread started here had it, so one can be sent
/// without choosing. With a bot the model is that of its threads until one is picked; the bot's own setup stays. Without
/// a bot it runs on the agent and model the panel picks, at first the last such thread's on that computer in its
/// mode, else in the agent's Auto mode.
/// Text only: `startThread` takes no files. Sent, the page becomes the new thread's chat once it
/// has its thread, so Back goes to the list; with none within 10 seconds, the list, then the bot's details
/// (`openDetails`; a thread without a bot: nothing).
public struct NewThreadView: View {
    let bots: [RosterItem]
    /// The computers a thread without a bot can start on.
    let plains: [BotStore]
    let openDetails: (RosterItem) -> Void
    /// Goes to the started thread's bot's chat.
    let openChat: (RosterItem, WorkTask) -> Void
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismiss) private var dismiss
    /// Who it is with and where it works, once the user picked; until then as the last one, while that can be.
    @State private var picked: NewThreadChoice?
    /// Without a bot, what it runs on, and the mode the last one started in while on its agent (nil: the agent's Auto mode).
    @State private var agent = ThreadPick(login: AgentLogin(backend: ""), model: ThreadSetup.Model(id: nil))
    @State private var approval: ThreadSetup.Approval?
    @State private var error: String?
    /// The thread it started, shown in this page's place.
    @State private var started: ThreadTarget?

    /// One draft per computer for the new thread, whoever it's with.
    private static let draftKey = "thread/new"

    public init(bots: [RosterItem], plains: [BotStore], openDetails: @escaping (RosterItem) -> Void,
                openChat: @escaping (RosterItem, WorkTask) -> Void) {
        self.bots = bots
        self.plains = plains
        self.openDetails = openDetails
        self.openChat = openChat
    }

    /// Claude Code where it's ready on `plain`, else the first agent that is (the desktop's); no agent without one.
    private static func defaultAgent(on plain: BotStore?) -> ThreadPick {
        let seats = plain?.readySeats(on: AgentLogin(backend: "")) ?? []
        let login = (seats.first { $0.login == AgentLogin(backend: "claude") } ?? seats.first)?.login ?? AgentLogin(backend: "")
        return ThreadPick(login: login, model: ThreadSetup.Model(id: nil))
    }

    private var choice: NewThreadChoice? {
        if let picked, accounts.store(for: picked.computerId) != nil { return picked }
        return .first(last: accounts.lastNewThread, bots: bots.map(\.ref), lead: bots.first(where: \.bot.lead)?.ref, plains: plains.map(\.computer.id))
    }
    /// The computer it starts on.
    private var box: BotStore? { choice.flatMap { accounts.store(for: $0.computerId) } }
    /// The bot it's with; nil for no bot, or for one that went away with its computer.
    private var bot: RosterItem? { choice.flatMap { choice in bots.first { choice.isWith($0.ref) } } }
    /// `box` for a thread without a bot.
    private var plain: BotStore? { choice?.botId == nil ? box : nil }

    public var body: some View {
        if let started, let store = accounts.store(for: started.of.ref.computerId) {
            ThreadChatView(botId: started.of.bot.id, task: started.task, openChat: { openChat(started.of, $0) })
                .environment(store)
        } else {
            page
        }
    }

    private var page: some View {
        intro
            .padding(.horizontal, Space.s24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Palette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { footer }
            .threadBar { EmptyView() }
            // Words in the box are for whom it showed as they were typed.
            .modifier(WordsInBox(box: box, draftKey: Self.draftKey) { if picked == nil { picked = choice } })
            // Another computer, or no bot any more: its own default agent, then what the last thread without a bot there ran on
            // (while that can still run), unless the user picked already.
            .onChange(of: plain?.computer.id, initial: true) {
                agent = Self.defaultAgent(on: plain)
                approval = nil
            }
            .task(id: plain?.computer.id) {
                let initial = Self.defaultAgent(on: plain)
                guard let setup = await plain?.lastPlainThread(), let last = ThreadPick(last: setup), agent == initial else { return }
                agent = last
                approval = setup.approval
            }
    }

    /// Who it's with and "New thread with …", as the desktop's intro.
    @ViewBuilder private var intro: some View {
        let name = bot?.bot.name ?? plain?.backendName(agent.login.backend)
        VStack(spacing: Space.s14) {
            if let bot {
                BotAvatar(bot: bot.bot, size: 72, animated: false)
            } else if let plain {
                AgentIcon(registry: plain.agentRegistry(agent.login.backend), size: 56)
            }
            if let name {
                Text(L10n.tr("New thread with {name}").replacingOccurrences(of: "{name}", with: name))
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
            }
        }
    }

    /// Its choices over the chat's composer, and why it didn't go.
    @ViewBuilder private var footer: some View {
        if let choice, let box {
            VStack(alignment: .leading, spacing: Space.s8) {
                BoxPillRow {
                    NewThreadWho(bots: bots, plains: plains, choice: choice, choose: choose)
                    if choice.botId == nil || bot != nil {
                        NewThreadWhere(plains: plains, bot: bot?.bot, box: box, choice: choice, choose: choose)
                        NewThreadModel(box: box, shown: botRunsOn ?? agent) { modelPanel(on: box) }
                    }
                }
                Composer(botId: choice.botId ?? "", replyingTo: .constant(nil),
                         start: ComposerStart(draftKey: Self.draftKey, ready: bot != nil || (plain != nil && !agent.login.backend.isEmpty), send: send))
                    .environment(box)
                if let error {
                    Text(L10n.tr(error))
                        .font(.caption)
                        .foregroundStyle(Palette.danger)
                        .textSelection(.enabled)
                        .padding(.horizontal, Space.s24)
                        .padding(.bottom, Space.s8)
                }
            }
        }
    }

    /// Starts it as `next` says. On another computer the words in the box go along, and what was typed for that one waits here.
    private func choose(_ next: NewThreadChoice) {
        if let box, let other = accounts.store(for: next.computerId), other !== box {
            let words = box.composerDraft(for: Self.draftKey)
            if !words.isEmpty {
                box.setComposerDraft(other.composerDraft(for: Self.draftKey), for: Self.draftKey)
                other.setComposerDraft(words, for: Self.draftKey)
            }
        }
        picked = next
    }

    /// With a bot, its threads' models and that model's settings, on the login they start on; without one every agent ready
    /// on the computer, and the mode.
    @ViewBuilder private func modelPanel(on box: BotStore) -> some View {
        if let login = botRunsOn?.login {
            ModelPanel(backend: login.backend, loginProfile: login.loginProfile, model: botModel.id, options: botModel.options,
                       seats: box.readySeats(on: login).filter { $0.login == login }, pickSeat: { _ in })
        } else {
            ModelPanel(backend: agent.login.backend, loginProfile: agent.login.loginProfile, model: $agent.model.id, options: $agent.model.options,
                       mode: Binding(get: { approval?.mode ?? AgentMode.auto }, set: { approval = ThreadSetup.Approval(mode: $0) }),
                       seats: box.readySeats(on: agent.login), pickSeat: { seat in
                           if seat.backend != agent.login.backend { approval = nil }
                           agent = ThreadPick(login: seat, model: ThreadSetup.Model(id: nil))
                       })
        }
    }

    /// What the chosen bot's thread runs on; nil without a bot.
    private var botRunsOn: ThreadPick? { choice.flatMap { choice in bot?.bot.pick(for: choice) } }

    /// Its model, as the panel changes it: first the model, then its settings, so the second change starts from the first one's
    /// result and not from what the panel was drawn with.
    private var botModel: Binding<ThreadSetup.Model> {
        Binding(get: { botRunsOn?.model ?? ThreadSetup.Model(id: nil) }, set: { model in
            guard var next = choice, let login = botRunsOn?.login else { return }
            next.model = ThreadPick(login: login, model: model)
            choose(next)
        })
    }

    /// Starts the thread; true once the computer took it. Its chat then takes this page's place.
    private func send(_ text: String) async -> Bool {
        guard let choice, let box else { return false }
        let setup = choice.botId == nil
            ? .plain(agent.login, home: choice.cwd ?? box.plainThreadFolder, model: agent.model.id, options: agent.model.options, approval: approval)
            : bot?.bot.setup(for: choice, takesPlace: box.hello?.threadPlace == true)
        error = nil
        let botId: String, taskId: String
        do {
            (botId, taskId) = try await box.startThread(botId: choice.botId, text: text, setup: setup)
        } catch {
            self.error = error.localizedDescription
            return false
        }
        accounts.lastNewThread = choice
        box.setComposerDraft("", for: Self.draftKey)
        let task = await box.threadStarted(botId: botId, taskId: taskId)
        guard !Task.isCancelled, let item = accounts.item(box.computer.id, botId: botId) else { return true }
        if let task {
            started = ThreadTarget(of: item, task: task)
        } else {
            dismiss()
            if !item.bot.plain { openDetails(item) }
        }
        return true
    }
}

/// Tells once words stand in the box, also as it opens. It reads the draft in a body of its own: read in the page's, every letter
/// typed would draw the page and build its choices' menus again.
private struct WordsInBox: ViewModifier {
    let box: BotStore?
    let draftKey: String
    let tell: () -> Void

    func body(content: Content) -> some View {
        content.onChange(of: box?.composerDraft(for: draftKey).isEmpty == false, initial: true) { _, typed in
            if typed { tell() }
        }
    }
}
