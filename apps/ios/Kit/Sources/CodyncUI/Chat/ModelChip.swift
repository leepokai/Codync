import CodyncKit
import SwiftUI

/// What a bot's chat runs on, in its message box (the desktop's `BotRunOptions`): the agent actually running (a
/// fallback's while it's on one, with ↪, and a dot once the bot's own login recovered), its login and model. It opens
/// the agent and model picker, whose rows are the installed agents' logins (a resting one says when it resets, or why
/// it can't answer). A pick of an agent, login or model goes to the host a moment after it's made (`setChatModel`,
/// `hello.chatModel`): it becomes the bot's own, the agent it ran on first among its fallbacks. An older host saves the
/// bot instead, as its Settings would. Its permissions (the mode), Fast mode and summarizing are the bot's own, so a
/// fallback's panel shows them as they are. The chip, not its sheet, keeps the draft and the save, so closing the sheet
/// right after a pick still saves it (a typed model ID isn't saved per keystroke: each save starts a new agent
/// session).
struct ModelChip: View {
    let bot: Bot
    @Environment(BotStore.self) private var model
    @State private var open = false
    /// The bot's settings: its mode and Fast mode (and on an older host, its agent and model).
    @State private var form: AutosavedDraft
    /// What the chat runs on, as picked here (`setChatModel`).
    @State private var pick: ThreadPick
    /// The pick sent last, until the bot shows it: what the next pick is weighed against.
    @State private var sent: ThreadPick?
    @State private var saveError: String?
    /// The save sent last: not cancelled with the next change (the host applies it anyway), and awaited before the
    /// next one is weighed against the bot.
    @State private var saving: Task<Void, Never>?

    init(bot: Bot) {
        self.bot = bot
        _form = State(initialValue: AutosavedDraft(bot))
        _pick = State(initialValue: bot.chatPick)
    }

    var body: some View {
        let shown = bot.chatPick
        Button { open = true } label: {
            RunChipLabel(registry: model.agentRegistry(shown.login.backend), account: model.accountName(shown.login),
                         model: model.chipName(shown), run: bot.fallbackRun,
                         waits: bot.modeWaits.map { WaitingMode.line($0, catalog: model.models(for: shown.login)) })
        }
        .buttonStyle(PressScale())
        .readsModelName(of: shown, from: model)
        // Saving needs the computer, as the settings' Save does.
        .disabled(model.connection != .online)
        .accessibilityLabel(L10n.tr("Model"))
        .help(L10n.tr("Model"))
        .codyncSheet(isPresented: $open) {
            ModelSheet(bot: bot, draft: $form.draft, pick: $pick, error: saveError)
        }
        .opensForBox($open)
        // A change made elsewhere (a bot that manages the team, another device) replaces each field not edited here.
        .onChange(of: BotDraft(bot)) {
            if form.draft.id == bot.id { form.follow(bot) } else { form = AutosavedDraft(bot) }
        }
        // The chat moved (a fallback, Switch back, another device): a pick not changed here follows it.
        .onChange(of: bot.chatPick) { base, fresh in
            if fresh == sent { sent = nil }
            if sent == nil, pick == base { pick = fresh }
        }
        .task(id: form.draft) { await autosave() }
        .task(id: pick) { await autosave(pick) }
    }

    private func autosave() async {
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        // Only what was edited goes out, on top of the bot as the host has it now. A chip that appeared just before the
        // bot's agent changed would otherwise save the old agent back.
        let form = form
        guard !Task.isCancelled, let saved = model.bots[bot.id], form.draft.isValid, let edits = form.send(over: saved) else { return }
        await save { form.landed(try await model.save(edits.normalized(saved: saved))) } failed: { form.landed(nil) }
    }

    private func autosave(_ pick: ThreadPick) async {
        guard model.picksChatModel else { return }
        try? await Task.sleep(for: .milliseconds(600))
        guard !Task.isCancelled else { return }
        await saving?.value
        guard !Task.isCancelled, pick != (sent ?? bot.chatPick) else { return }
        sent = pick
        await save { try await model.setChatModel(bot.id, pick: pick) } failed: { sent = nil }
    }

    private func save(_ op: @escaping @MainActor () async throws -> Void, failed: @escaping @MainActor () -> Void = {}) async {
        let save = Task {
            do {
                try await op()
                saveError = nil
            } catch {
                failed()
                if open { saveError = error.localizedDescription } else { model.lastError = error.localizedDescription }
            }
        }
        saving = save
        await save.value
    }
}

/// The chat's agent, login and model: the desktop's model panel. On a fallback it opens on that step, under a status
/// row with Switch back; the permissions, Fast mode and summarizing are the bot's own, shown there as they are (`locked`).
private struct ModelSheet: View {
    let bot: Bot
    @Binding var draft: BotDraft
    @Binding var pick: ThreadPick
    let error: String?
    @Environment(BotStore.self) private var model

    var body: some View {
        if model.picksChatModel {
            ModelPanel(backend: pick.login.backend, loginProfile: pick.login.loginProfile, model: $pick.model.id,
                       options: $pick.model.options,
                       fast: Binding(get: { draft.fastMode ?? false }, set: { draft.fastMode = $0 }),
                       bot: bot, mode: Binding(get: { draft.mode == bot.mode ? bot.runningMode ?? draft.mode : draft.mode },
                                               set: { draft.mode = $0 }), waiting: waiting, compaction: compaction, botSettings: $draft,
                       seats: model.readySeats(on: pick.login), pickModel: { pick = ThreadPick(login: $0, model: $1) },
                       notes: notes(pick.login), status: status, resting: bot.resting,
                       locked: bot.agentStep == nil ? nil : Self.locked)
        } else {
            // An older host: the panel saves the bot's own agent and model.
            ModelPanel(backend: draft.backend, loginProfile: draft.loginProfile, model: $draft.model, options: $draft.modelOptions,
                       fast: Binding(get: { draft.fastMode ?? false }, set: { draft.fastMode = $0 }), bot: bot, mode: $draft.mode,
                       compaction: compaction, botSettings: $draft,
                       seats: model.readySeats(on: draft.login), pickModel: { login, model in
                           draft.setAgent(login)
                           draft.model = model.id
                           draft.modelOptions = model.options
                       },
                       notes: notes(draft.login), resting: bot.resting)
        }
    }

    /// On a fallback: the permissions, Fast mode and summarizing are the bot's own, which the fallback follows.
    static let locked = "The bot's own settings, which its fallbacks follow. Change them in Settings."

    /// When the bot's chat is summarized, where Codync can do it (`Bot.compaction`).
    private var compaction: Binding<CompactionThreshold>? {
        guard bot.compaction != nil else { return nil }
        return Binding(get: { draft.compaction ?? .off }, set: { draft.compaction = $0 })
    }

    private var waiting: WaitingMode? {
        bot.modeWaits.map { WaitingMode(waits: $0) { model.applyModeNow(bot.id) } }
    }

    private var status: RunStatusRow? {
        bot.fallbackRun.map { run in model.runStatus(run, offline: model.isOffline) { model.switchBack(bot.id) } }
    }

    private func notes(_ login: AgentLogin) -> [(text: String, tone: Color)] {
        var notes: [(text: String, tone: Color)] = []
        if let rest = bot.rest(of: login) { notes.append((L10n.tr(rest.line), Palette.secondary)) }
        notes.append((L10n.tr("Changing the model starts a new agent session. Chat history is kept."), Palette.secondary))
        if let error { notes.append((L10n.tr(error), Palette.danger)) }
        return notes
    }
}
