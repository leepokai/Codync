import CodyncKit
import SwiftUI

/// What a bot's chat runs on, in its message box (the desktop's `BotRunOptions`): the agent's logo and the model. It
/// opens the agent and model picker, whose rows are the installed agents' logins; each change is saved to the bot a
/// moment after it's made, as its Settings would (a typed model ID isn't saved per keystroke: each save starts a new
/// agent session). The chip, not its sheet, keeps the draft and the save, so closing the sheet right after a pick
/// still saves it. On a fallback it shows that step (`chatRun`): another model of its login is the step's, and another
/// agent or login becomes the bot's own, which it goes back to once saved (as Switch back).
struct ModelChip: View {
    let bot: Bot
    @Environment(BotStore.self) private var model
    @State private var open = false
    @State private var draft: BotDraft
    @State private var saveError: String?
    /// The save sent last: not cancelled with the next change (the host applies it anyway), and awaited before the
    /// next one is weighed against the bot.
    @State private var saving: Task<Void, Never>?
    /// A login picked while the bot is on a fallback: once a save of it lands, the bot goes back to it.
    @State private var backTo: AgentLogin?

    init(bot: Bot) {
        self.bot = bot
        _draft = State(initialValue: BotDraft(bot))
    }

    var body: some View {
        Button { open = true } label: {
            ChipLabel {
                AgentIcon(registry: model.agentRegistry(bot.runningAgent), size: 14)
                Text(shownModel ?? L10n.tr("Default"))
            }
        }
        .buttonStyle(PressScale())
        // Saving needs the computer, as the settings' Save does.
        .disabled(model.connection != .online)
        .accessibilityLabel("Model")
        .help("Model")
        .codyncSheet(isPresented: $open) {
            ModelSheet(bot: bot, draft: $draft, error: saveError, pickOnFallback: pickOnFallback)
        }
        // A change made elsewhere (a bot that manages the team, another device) replaces each field not edited here.
        .onChange(of: BotDraft(bot)) { base, fresh in
            guard base.id == fresh.id else {
                (draft, backTo) = (fresh, nil)
                return
            }
            draft = draft.rebased(from: base, onto: fresh)
        }
        .task(id: draft) { await autosave(draft) }
    }

    /// The model it runs on now: on a fallback, that step's.
    private var shownModel: String? {
        switch bot.chatRun {
        case .own: bot.model
        case let .step(at, _): bot.fallbacks?[at].model
        case let .gone(_, model): model
        }
    }

    private func autosave(_ draft: BotDraft) async {
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        guard !Task.isCancelled, let saved = model.bots[bot.id], draft != BotDraft(saved), draft.isValid else { return }
        let save = Task {
            do {
                _ = try await model.save(draft.normalized)
                saveError = nil
                if let back = backTo, draft.login == back {
                    backTo = nil
                    model.switchBack(bot.id)
                }
            } catch {
                backTo = nil
                if open { saveError = error.localizedDescription } else { model.lastError = error.localizedDescription }
            }
        }
        saving = save
        await save.value
    }

    /// A login picked while the bot runs on a fallback (`ChatRun.seatPick`): its own goes back right away, another is
    /// saved as its own first.
    private func pickOnFallback(_ login: AgentLogin) {
        let pick = bot.chatRun.seatPick(login, own: BotDraft(bot).login)
        guard pick != .stay else { return }
        draft.setAgent(login)
        if pick == .switchBack {
            backTo = nil
            model.switchBack(bot.id)
        } else {
            backTo = login
        }
    }
}

/// The bot's agent, login and model: the desktop's model panel. On a fallback, that step's agent, login and model;
/// how the bot is approved and Fast mode stay its own agent's, in Settings.
private struct ModelSheet: View {
    let bot: Bot
    @Binding var draft: BotDraft
    let error: String?
    /// A login picked on a fallback (`ModelChip.pickOnFallback`).
    let pickOnFallback: (AgentLogin) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        switch bot.chatRun {
        case .own:
            ModelPanel(backend: draft.backend, loginProfile: draft.loginProfile, model: $draft.model, options: $draft.modelOptions,
                       fast: Binding(get: { draft.fastMode ?? false }, set: { draft.fastMode = $0 }), bot: bot, approvals: $draft,
                       seats: model.readySeats(on: draft.login), pickSeat: { draft.setAgent($0) },
                       notes: notes)
        case let .step(at, login):
            ModelPanel(backend: login.backend, loginProfile: login.loginProfile, model: stepModel(at, login),
                       options: stepOptions(at, login), seats: model.readySeats(on: login), pickSeat: pickOnFallback,
                       notes: notes)
        case let .gone(login, shown):
            ModelPanel(backend: login.backend, loginProfile: login.loginProfile, model: .constant(shown), options: .constant([:]),
                       seats: model.readySeats(on: login), pickSeat: pickOnFallback, notes: notes)
        }
    }

    /// Step `at` of the draft's chain, if it has one there.
    private func step(_ at: Int) -> BotFallback? {
        guard let fallbacks = draft.fallbacks, fallbacks.indices.contains(at) else { return nil }
        return fallbacks[at]
    }

    /// Step `at`'s model in the draft, while it is still that step.
    private func stepModel(_ at: Int, _ login: AgentLogin) -> Binding<String?> {
        Binding(get: { step(at)?.model },
                set: { value in if step(at)?.login == login { draft.fallbacks?[at].model = value } })
    }

    private func stepOptions(_ at: Int, _ login: AgentLogin) -> Binding<[String: String]> {
        Binding(get: { step(at)?.modelOptions ?? [:] },
                set: { value in if step(at)?.login == login { draft.fallbacks?[at].modelOptions = value } })
    }

    private var notes: [(text: String, tone: Color)] {
        var notes: [(text: String, tone: Color)] = []
        if let rest = bot.rest(of: draft.login) { notes.append((L10n.tr(rest.line), Palette.secondary)) }
        notes.append((L10n.tr("Changing the model starts a new agent session. Chat history is kept."), Palette.secondary))
        if let error { notes.append((L10n.tr(error), Palette.danger)) }
        return notes
    }
}
