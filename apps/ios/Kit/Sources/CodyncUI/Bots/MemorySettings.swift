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

/// How dreaming runs: its model (Auto, then the agent's own), the quiet time before a run and the messages it reads.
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

    private var pickers: some View {
        VStack(spacing: 8) {
            row("Model", ChoicePicker(selection: Binding(get: { bot.dreamModel ?? "" }, set: { id in
                host.setMemorySetting(bot) { $0.dreamModel = id; $1.dreamModel = id.isEmpty ? nil : id }
            }), options: modelOptions))
            row("Runs after quiet time", ChoicePicker(selection: Binding(get: { bot.dreamIdleMinutes ?? Self.defaults.idle }, set: { n in
                host.setMemorySetting(bot) { $0.dreamIdleMinutes = n; $1.dreamIdleMinutes = n }
            }), options: Self.idle.map { ($0, L10n.tr("{count} min").replacingOccurrences(of: "{count}", with: "\($0)")) }))
            row("Messages a run", ChoicePicker(selection: Binding(get: { bot.dreamBatch ?? Self.defaults.batch }, set: { n in
                host.setMemorySetting(bot) { $0.dreamBatch = n; $1.dreamBatch = n }
            }), options: Self.batch.map { ($0, "\($0)") }))
        }
        .task(id: models.key(host, backend: bot.backend, loginProfile: bot.loginProfile)) {
            await models.load(host, backend: bot.backend, loginProfile: bot.loginProfile, animation: Motion.layout)
        }
    }

    /// Auto, then the agent's models but its default; the chosen one stays listed when the agent no longer offers it.
    private var modelOptions: [(id: String, label: String)] {
        let catalog = models.catalog
        let listed = (catalog?.models ?? []).filter { $0.id != catalog?.agentDefault?.id }
        var options = [(id: "", label: L10n.tr("Auto"))] + listed.map { (id: $0.id, label: $0.name) }
        if let chosen = bot.dreamModel, !options.contains(where: { $0.id == chosen }) { options.append((chosen, chosen)) }
        return options
    }

    private func row(_ title: String, _ picker: some View) -> some View {
        HStack(spacing: 8) {
            Text(L10n.tr(title)).frame(maxWidth: .infinity, alignment: .leading)
            picker
        }
    }
}
