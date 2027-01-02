import CodyncKit
import SwiftUI

/// The page a thread starts from, the Threads tab's while a new one stands in it: the desktop's `ThreadStart`, a chat nothing was
/// said in yet. In the middle who it's with (the bot's avatar, or without a bot the agent's logo) and "New thread with …";
/// at its end the chat's composer, and over that what the desktop's box has in its row: who it is with (`NewThreadWho`), where it
/// works (`NewThreadWhere`) and what it runs on (`NewThreadModel`), each as the last thread started here had it, so one can be sent
/// without choosing. With a bot the model is that of its threads until one is picked; the bot's own setup stays. Without
/// a bot it runs on the agent and model the panel picks, at first the last such thread's on that computer in its
/// mode, else in the agent's Auto mode.
/// Text only: `startThread` takes no files. Sent, the thread takes the page's place (`AccountStore.begin`).
public struct NewThreadView: View {
    /// The bots a thread can start with, also while their computer isn't connected.
    let bots: [RosterItem]
    /// The computers a thread without a bot can start on.
    let plains: [BotStore]
    /// The box takes the keyboard, once.
    @Binding var typing: Bool
    @Environment(AccountStore.self) private var accounts
    /// What the last thread without a bot on `plain` ran on, once the computer said.
    @State private var lastPlain: ThreadSetup?
    @State private var error: String?
    /// The thread is on its way: it goes as it was sent, so its choices can't change.
    @State private var sending = false
    /// Whether the intro has room, once that is known.
    @State private var introFits: Bool?
    /// Whether the box is written in: its choices stand over it then.
    @State private var opening = BoxOpening()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(bots: [RosterItem], plains: [BotStore], typing: Binding<Bool>) {
        self.bots = bots
        self.plains = plains
        _typing = typing
    }

    /// Claude Code where it's ready on `plain`, else the first agent that is (the desktop's); no agent without one.
    private static func defaultAgent(on plain: BotStore?) -> ThreadPick {
        let seats = plain?.readySeats(on: AgentLogin(backend: "")) ?? []
        let login = (seats.first { $0.login == AgentLogin(backend: "claude") } ?? seats.first)?.login ?? AgentLogin(backend: "")
        return ThreadPick(login: login, model: ThreadSetup.Model(id: nil))
    }

    /// The bots it can be with now.
    private var offered: [RosterItem] { bots.filter { accounts.store(for: $0.ref.computerId)?.connection == .online } }

    /// Who it is with and where it works, once something was picked or typed; until then as the last one, while that can be.
    private var choice: NewThreadChoice? {
        if let picked = accounts.newThread, accounts.store(for: picked.computerId) != nil { return picked }
        // With nothing connected yet it opens as it will be.
        let able = offered.isEmpty && !plains.contains { $0.connection == .online } ? bots : offered
        return .first(last: accounts.lastNewThread, bots: able.map(\.ref), lead: able.first(where: \.bot.lead)?.ref, plains: plains.map(\.computer.id))
    }
    /// The computer it starts on.
    private var box: BotStore? { choice.flatMap { accounts.store(for: $0.computerId) } }
    /// The bot it's with; nil for no bot, or for one that went away with its computer.
    private var bot: RosterItem? { choice.flatMap { choice in bots.first { choice.isWith($0.ref) } } }
    /// `box` for a thread without a bot.
    private var plain: BotStore? { choice?.botId == nil ? box : nil }
    /// Without a bot, what it runs on and its mode.
    private var agent: ThreadPick {
        let first = Self.defaultAgent(on: plain)
        return choice?.plainPick(last: lastPlain, first: first) ?? first
    }
    private var approval: ThreadSetup.Approval? { choice?.plainApproval(last: lastPlain) }

    public var body: some View {
        Color.clear
            .overlay { intro }
            .coordinateSpace(.named(Self.middle))
            .background(Palette.background)
            .pageEnd(onTabs: true, spacing: 0) { footer }
            .safeAreaInset(edge: .top, spacing: 0) { CallBarSlot() }
            .threadBar {
                // Unseen: VoiceOver finds the intro's words here while that has no room. Without a bot no pill says the agent's name.
                Color.clear
                    .frame(width: 120, height: 44)
                    .accessibilityElement()
                    .accessibilityLabel(words ?? "")
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityHidden(introFits != false || words == nil)
            }
            // Words in the box are for whom it showed as they were typed.
            .modifier(WordsInBox(box: box, draftKey: BotStore.newThreadDraft) { if accounts.newThread == nil { accounts.newThread = choice } })
            // Another computer, or no bot any more, has its own.
            .onChange(of: plain?.computer.id) { lastPlain = nil }
            .task(id: plain?.computer.id) {
                let last = await plain?.lastPlainThread()
                if !Task.isCancelled { lastPlain = last }
            }
            .tracked(.screenViewed(.newThread))
    }

    /// What the bar and the box leave free.
    private static let middle = "middle"

    private var words: String? {
        let name = bot?.bot.name ?? plain?.backendName(agent.login.backend)
        return name.map { L10n.tr("New thread with {name}").replacingOccurrences(of: "{name}", with: $0) }
    }

    /// Who it's with and "New thread with …", as the desktop's intro. It shows only while the whole of it has room: a small phone's
    /// keyboard, a long message and large text can each take that.
    private var intro: some View {
        VStack(spacing: Space.s14) {
            if let bot {
                BotAvatar(bot: bot.bot, size: 72, animated: false)
            } else if let plain {
                AgentIcon(registry: plain.agentRegistry(agent.login.backend), size: 56)
            }
            if let words {
                Text(words)
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
            }
        }
        .padding(.horizontal, Space.s24)
        // Clear of the bar and of the box, too.
        .padding(.vertical, Space.s8)
        .fixedSize(horizontal: false, vertical: true)
        .onGeometryChange(for: Bool.self) { $0.size.height <= $0.bounds(of: .named(Self.middle))?.height ?? 0 } action: { fits in
            // The page opens with it or without; what changes later fades.
            withAnimation(introFits == nil ? nil : Motion.reduced(Motion.fade, reduceMotion)) { introFits = fits }
        }
        .opacity(introFits == true ? 1 : 0)
    }

    /// Its choices over the chat's composer, and why it didn't go.
    @ViewBuilder private var footer: some View {
        if let choice, let box {
            VStack(alignment: .leading, spacing: 0) {
                BoxPillRow {
                    NewThreadWho(bot: bot?.bot, bots: offered, plains: plains, choice: choice, choose: choose)
                    if choice.botId == nil || bot != nil {
                        NewThreadWhere(plains: plains, bot: bot?.bot, box: box, choice: choice, choose: choose)
                    }
                }
                .disabled(sending)
                .padding(.bottom, Space.s8)
                // Kept while it doesn't show: what a pill opened stays open.
                .frame(height: opening.showsChoices ? nil : 0, alignment: .bottom)
                .allowsHitTesting(opening.showsChoices)
                .accessibilityHidden(!opening.showsChoices)
                .animation(Motion.fade) { $0.opacity(opening.showsChoices ? 1 : 0) }
                Composer(botId: choice.botId ?? "", replyingTo: .constant(nil),
                         start: ComposerStart(draftKey: BotStore.newThreadDraft, ready: bot != nil || (plain != nil && !agent.login.backend.isEmpty),
                                              takesKeyboard: $typing, modelName: box.chipName(botRunsOn ?? agent),
                                              modelButton: AnyView(NewThreadModel(box: box, shown: botRunsOn ?? agent) { modelPanel(on: box) }),
                                              opening: opening, send: send),
                         bottom: Space.s8)
                    .environment(box)
                if let error {
                    Text(L10n.tr(error))
                        .font(.caption)
                        .foregroundStyle(Palette.danger)
                        .textSelection(.enabled)
                        .padding(.horizontal, Space.s24)
                        .padding(.vertical, Space.s8)
                }
            }
            .environment(\.boxOpening, opening)
        }
    }

    /// Starts it as `next` says. On another computer the words in the box go along, and what was typed for that one waits here.
    private func choose(_ next: NewThreadChoice) {
        if let box, let other = accounts.store(for: next.computerId), other !== box { box.moveComposerDraft(BotStore.newThreadDraft, to: other) }
        accounts.newThread = next
    }

    /// With a bot, its threads' models and that model's settings, on the login they start on; without one every agent ready
    /// on the computer, and the mode.
    @ViewBuilder private func modelPanel(on box: BotStore) -> some View {
        if let login = botRunsOn?.login {
            ModelPanel(backend: login.backend, loginProfile: login.loginProfile, model: model.id, options: model.options,
                       seats: box.readySeats(on: login).filter { $0.login == login })
        } else {
            ModelPanel(backend: agent.login.backend, loginProfile: agent.login.loginProfile, model: model.id, options: model.options,
                       mode: Binding(get: { approval?.mode ?? AgentMode.auto }, set: { pick(agent, approval: ThreadSetup.Approval(mode: $0)) }),
                       seats: box.readySeats(on: agent.login), pickSeat: { seat in
                           pick(ThreadPick(login: seat, model: ThreadSetup.Model(id: nil)), approval: seat.backend == agent.login.backend ? approval : nil)
                       })
        }
    }

    /// What the chosen bot's thread runs on; nil without a bot.
    private var botRunsOn: ThreadPick? { choice.flatMap { choice in bot?.bot.pick(for: choice) } }

    /// Its model, as the panel changes it: first the model, then its settings, so the second change starts from the first one's
    /// result and not from what the panel was drawn with.
    private var model: Binding<ThreadSetup.Model> {
        Binding(get: { (botRunsOn ?? agent).model }, set: { model in
            if let choice, let bot { choose(bot.bot.choosing(model, in: choice)) } else { pick(ThreadPick(login: agent.login, model: model), approval: approval) }
        })
    }

    /// Without a bot: what it runs on from here, in `approval`'s mode.
    private func pick(_ pick: ThreadPick, approval: ThreadSetup.Approval?) {
        if let choice { choose(choice.choosing(pick, approval: approval)) }
    }

    private func send(_ text: String) async {
        guard let choice, let box else { return }
        let setup = choice.botId == nil
            ? .plain(agent.login, home: choice.cwd ?? box.plainThreadFolder, model: agent.model.id, options: agent.model.options, approval: approval)
            : bot?.bot.setup(for: choice, takesPlace: box.placesThreads)
        error = nil
        sending = true
        defer { sending = false }
        do {
            try await accounts.begin(text, as: choice, on: box, setup: setup)
        } catch {
            self.error = error.localizedDescription
        }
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
