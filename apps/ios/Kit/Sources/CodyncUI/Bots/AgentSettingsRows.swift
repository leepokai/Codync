import CodyncKit
import SwiftUI

/// An agent a bot is set to run on, in a settings card: the bot's own, its threads' or dreaming's. Its row opens the
/// model panel of the chat (`ModelPanel`), which picks its agent, login, model and settings; Permissions, where this
/// place sets them, are a row of their own. While the chat runs on a fallback, the bot's own says why, with Switch back.
struct AgentSettingsRows: View {
    @Binding var step: BotFallback
    /// The saved bot: its resting agents, the fallback it's on, and whether its sessions offer Fast mode.
    let bot: Bot?
    let onAgentChange: (AgentLogin) -> Void
    var fast: Binding<Bool>?
    var mode: Binding<String?>?
    var compaction: Binding<CompactionThreshold>?
    /// The bot's own settings, for its cache switches in the summarizing menu (the bot's own agent only).
    var botSettings: Binding<BotDraft>?
    /// A custom agent's command: where it is set, the agents end on Custom command.
    var command: Binding<String?>?
    /// The steps behind the bot's own agent as the form has them, nil for another agent: the chat's fallback is named
    /// under the bot's own unless its row, marked In use, is among them.
    var fallbacks: [BotFallback]?
    let place: AnalyticsEvent.AgentPanelPlace
    @Environment(BotStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var models = AgentModelCatalog()
    @State private var open = false

    private var run: FallbackRun? { fallbacks == nil ? nil : bot?.fallbackRun }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            AgentRow(agent: shown) {
                open = true
                Analytics.shared.capture(.agentPanelOpened(place))
            }
            if let bot, let run { FallbackReason(bot: bot, run: run, listed: fallbacks ?? []).transition(.opacity) }
        }
        .codyncSheet(isPresented: $open) { panel }
        if let mode {
            // The value goes under the label where a line can't hold both.
            ViewThatFits(in: .horizontal) {
                ValueRow("Permissions") { ModeMenu(mode: mode, catalog: models.modeCatalog, outlined: true) }
                VStack(alignment: .leading, spacing: Space.s10) {
                    Text(L10n.tr("Permissions")).foregroundStyle(Palette.text)
                    ModeMenu(mode: mode, catalog: models.modeCatalog, outlined: true)
                }
            }
            // Only Permissions belong to one bot (Antigravity's Turbo), so only their row asks for its own list.
            .task(id: models.key(store, backend: step.backend, loginProfile: step.loginProfile, botId: bot?.id)) {
                await loadModes()
            }
        }
    }

    private func loadModes() async {
        await models.load(store, backend: step.backend, loginProfile: step.loginProfile, botId: bot?.id,
                          animation: Motion.reduced(Motion.fade, reduceMotion))
    }

    private var shown: AgentStepShown {
        var shown = store.shown(step, bot: bot, fast: fast?.wrappedValue == true, command: command?.wrappedValue)
        guard let run else { return shown }
        // The line under it says why; the row keeps only when a usage limit resets, its own model's included.
        shown.rest = run.isBack() ? nil : run.shortStatus().detail.map(store.filled)
        return shown
    }

    private var panel: some View {
        ModelPanel(backend: step.backend, loginProfile: step.loginProfile, model: $step.model, options: $step.modelOptions,
                   fast: fast, bot: bot, compaction: compaction, botSettings: botSettings,
                   seats: store.loginSeats(store.hello?.backends ?? [], on: step.login) + (command == nil ? [] : [.custom]), pickSeat: onAgentChange, notes: notes, resting: bot?.resting ?? [], command: command,
                   refreshed: { if mode != nil { await loadModes() } })
    }

    private var notes: [(text: String, tone: Color)] {
        var notes: [(text: String, tone: Color)] = []
        if let hint = store.hello?.backends.first(where: { $0.id == step.backend && !$0.available })?.installHint { notes.append((hint, Palette.warning)) }
        if let rest = bot?.rest(of: step.login) { notes.append((L10n.tr(rest.line), Palette.secondary)) }
        // Only the chat's and the threads' agents keep a session to start anew.
        if fast != nil { notes.append((L10n.tr("Changing the model starts a new agent session. Chat history is kept."), Palette.secondary)) }
        return notes
    }
}

/// Under the bot's own agent while its chat runs on a fallback: why in short ("Usage limit"), what runs instead where no
/// row of the form is marked In use, and Switch back. VoiceOver reads the whole sentence.
private struct FallbackReason: View {
    let bot: Bot
    let run: FallbackRun
    let listed: [BotFallback]
    @Environment(BotStore.self) private var store

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.s10) {
                reason.lineLimit(1)
                Spacer(minLength: 0)
                back
            }
            VStack(alignment: .leading, spacing: Space.s8) {
                reason
                back
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        // In line with the agent's name, past its logo.
        .padding(.leading, Space.s24 + Space.s12)
    }

    private var reason: some View {
        let short = run.shortStatus()
        let detail = run.isBack() ? short.detail.map(store.filled) : instead
        return Text(verbatim: [L10n.tr(short.reason), detail].compactMap(\.self).joined(separator: " · "))
            .font(.footnote)
            .foregroundStyle(Palette.secondary)
            .accessibilityLabel(bot.stepBannerPhrase(name: store.loginName).map(store.filled) ?? "")
    }

    private var instead: String? {
        guard let step = bot.agentStep?.fallback, !listed.contains(where: step.sameStep) else { return nil }
        let name = run.on == run.head
            ? store.models(for: run.on)?.models.first { $0.id == run.onModel }?.label ?? run.onModel ?? L10n.tr("Default")
            : store.loginName(run.on, own: run.on.backend == run.head.backend)
        return L10n.fill(L10n.tr("Using {to}"), ["to": name])
    }

    private var back: some View {
        Button(L10n.tr("Switch back")) { store.switchBack(bot.id) }
            .buttonStyle(.compactSecondary)
            .fixedSize()
            .disabled(store.isOffline)
    }
}
