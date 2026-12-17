import CodyncKit
import SwiftUI

/// Remembering the person, first in About you: this bot's own switch, for whichever memory it keeps; its line says it's
/// this bot's, as the facts under it are shared by every bot, and what the host makes of it (`rememberingPerson`: a bot
/// that doesn't use what the bots share keeps only the work).
struct MemoryPersonSwitch: View {
    let bot: Bot
    @Environment(BotStore.self) private var host

    var body: some View {
        Toggle(isOn: Binding(get: { bot.rememberPerson ?? true }, set: { on in
            host.setMemorySetting(bot) { $0.rememberPerson = on; $1.rememberPerson = on }
        })) { Text(L10n.tr("Remember things about you")) }
            .toggleStyle(.codync)
        MemoryNote(L10n.tr(bot.remembersPerson
            ? "This bot keeps what you tell it about yourself."
            : "Off: this bot remembers only the work, nothing about you as a person."))
    }
}

/// Codync's own memory beside the harness's, only where that is on; `turnOn` asks first, as both memories would then
/// be on.
struct CodyncMemorySwitch: View {
    let bot: Bot
    let turnOn: () -> Void
    @Environment(BotStore.self) private var host

    var body: some View {
        if bot.harnessMemory == true {
            let on = bot.codyncMemory ?? true
            Toggle(isOn: Binding(get: { on }, set: { next in
                if next { turnOn() } else { host.setMemorySetting(bot) { $0.codyncMemory = false; $1.codyncMemory = false } }
            })) { Text(L10n.tr("Codync's memory")) }
                .toggleStyle(.codync)
            MemoryNote(L10n.tr(on
                ? "Both memories are on: things may be remembered twice, and edits here don't reach {name}'s own memory."
                : "Off: {name}'s own memory is this bot's memory. What Codync kept stays here.")
                .replacingOccurrences(of: "{name}", with: host.backendName(bot.backend)))
        }
    }
}

/// A switch's quiet line under it.
private struct MemoryNote: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.footnote).foregroundStyle(Palette.secondary).frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// How dreaming runs: on the bot's agent (its model by a rule) or on one the user picked, the quiet time before a run
/// and the messages it reads.
struct DreamSettings: View {
    let bot: Bot
    @Environment(BotStore.self) private var host
    @State private var models = AgentModelCatalog()

    /// The quiet minutes and messages a run on offer, the host's defaults (20, 15) among them.
    static let idle = [5, 10, 20, 30, 60]
    static let batch = [5, 10, 15, 25, 40]
    static let defaults = (idle: 20, batch: 15)

    var body: some View {
        if bot.codyncMemory == false {
            Text(L10n.tr("Dreaming is off while Codync's memory is off."))
                .font(.footnote).foregroundStyle(Palette.secondary).frame(maxWidth: .infinity, alignment: .leading)
        } else {
            pickers
        }
    }

    private var backends: [Backend] { host.hello?.backends ?? [] }

    private func set(_ change: @escaping (inout BotDraft, inout Bot) -> Void) { host.setMemorySetting(bot, change) }

    /// Dreaming on `login`, starting on its agent's cheapest model.
    private func picked(_ login: AgentLogin) -> BotFallback {
        BotFallback(backend: login.backend, loginProfile: login.loginProfile,
                    model: backends.first { $0.id == login.backend }?.cheapest)
    }

    private func fix(_ step: BotFallback?) {
        set { $0.dreamAgent = step.map(DreamAgent.fixed) ?? .followsBot; $1.dreamAgent = step }
    }

    private var pickers: some View {
        VStack(spacing: 8) {
            row("Agent", ChoicePicker(selection: Binding(get: { bot.dreamAgent != nil }, set: { pick in
                // The bot's own agent and login, else (a custom command, which the app can't pick) the first one here.
                let own = backends.first { $0.id == bot.backend }
                let start = own.map { AgentLogin(backend: $0.id, loginProfile: bot.loginProfile) }
                    ?? backends.first { $0.available }.map { AgentLogin(backend: $0.id, loginProfile: nil) }
                fix(pick ? start.map(picked) : nil)
            }), options: [(false, L10n.tr("Same as this bot")), (true, L10n.tr("Pick one"))], fitsAvailableWidth: true))
            if let fixed = bot.dreamAgent {
                // The store's step, not the view's copy: the model picker writes twice in a row (model, then options).
                AgentStepRow(title: "Dreaming's agent", agent: Binding(get: { host.bots[bot.id]?.dreamAgent ?? fixed }, set: { fix($0) }), bot: bot,
                             onAgentChange: { login in
                                 var step = fixed.backend == login.backend ? fixed : picked(login)
                                 step.loginProfile = login.loginProfile
                                 fix(step)
                             })
            } else {
                row("Model", ChoicePicker(selection: Binding(get: { bot.dreamModelRule ?? .cheapest }, set: { rule in
                    set { $0.dreamModelRule = rule; $1.dreamModelRule = rule }
                }), options: [(.same, L10n.tr("Same as the bot")),
                              (.cheapest, cheapestLabel(backends.first { $0.id == bot.backend }, models.catalog)),
                              (.perAgent, L10n.tr("Per agent"))], fitsAvailableWidth: true))
                if bot.dreamModelRule == .perAgent {
                    let available = backends.filter(\.available)
                    ForEach(available.filter { $0.id == bot.backend } + available.filter { $0.id != bot.backend }) { backend in
                        PerAgentModelRow(bot: bot, backend: backend)
                    }
                }
            }
            row("Runs after quiet time", ChoicePicker(selection: Binding(get: { bot.dreamIdleMinutes ?? Self.defaults.idle }, set: { n in
                set { $0.dreamIdleMinutes = n; $1.dreamIdleMinutes = n }
            }), options: Self.idle.map { ($0, L10n.tr("{count} min").replacingOccurrences(of: "{count}", with: "\($0)")) }, fitsAvailableWidth: true))
            row("Messages a run", ChoicePicker(selection: Binding(get: { bot.dreamBatch ?? Self.defaults.batch }, set: { n in
                set { $0.dreamBatch = n; $1.dreamBatch = n }
            }), options: Self.batch.map { ($0, "\($0)") }, fitsAvailableWidth: true))
        }
        .task(id: models.key(host, backend: bot.backend, loginProfile: bot.loginProfile)) {
            await models.load(host, backend: bot.backend, loginProfile: bot.loginProfile, animation: Motion.layout)
        }
    }

    private func row(_ title: String, _ picker: some View) -> some View {
        HStack(spacing: 8) {
            Text(L10n.tr(title)).frame(maxWidth: .infinity, alignment: .leading).layoutPriority(1)
            picker
        }
    }
}

/// The Cheapest choice for agent `backend`: the model it runs on, by its name where the agent's list has it.
func cheapestLabel(_ backend: Backend?, _ catalog: AgentModels?) -> String {
    guard let id = backend?.cheapest else { return L10n.tr("Cheapest · uses the bot's model") }
    let name = catalog?.models.first { $0.id == id }?.name ?? id
    return L10n.tr("Cheapest · {name}").replacingOccurrences(of: "{name}", with: name)
}

/// Per agent: the model dreaming runs on while the bot is on `backend`, Cheapest (none named) first.
private struct PerAgentModelRow: View {
    let bot: Bot
    let backend: Backend
    @Environment(BotStore.self) private var host
    @State private var models = AgentModelCatalog()

    var body: some View {
        HStack(spacing: 8) {
            AgentIcon(registry: host.agentRegistry(backend.id), size: 18)
            Text(backend.name).frame(maxWidth: .infinity, alignment: .leading)
            ChoicePicker(selection: Binding(get: { bot.dreamModels?[backend.id] ?? "" }, set: { id in
                var map = bot.dreamModels ?? [:]
                map[backend.id] = id.isEmpty ? nil : id
                host.setMemorySetting(bot) { $0.dreamModels = map; $1.dreamModels = map }
            }), options: options, fitsAvailableWidth: true)
        }
        .task(id: models.key(host, backend: backend.id, loginProfile: nil)) {
            await models.load(host, backend: backend.id, loginProfile: nil, animation: Motion.layout)
        }
    }

    /// Cheapest, then the agent's models but its default; the chosen one stays listed when the agent no longer offers it.
    private var options: [(id: String, label: String)] {
        let catalog = models.catalog
        let listed = (catalog?.models ?? []).filter { $0.id != catalog?.agentDefault?.id }
        var options = [(id: "", label: cheapestLabel(backend, catalog))] + listed.map { (id: $0.id, label: $0.name) }
        if let chosen = bot.dreamModels?[backend.id], !options.contains(where: { $0.id == chosen }) { options.append((chosen, chosen)) }
        return options
    }
}
