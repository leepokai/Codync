import CodyncKit
import SwiftUI

// The Agent card's fallbacks (docs/features/agent-fallback.md): while the bot runs on one, a banner to switch back;
// after Model, its fallbacks in order, each picked in place, moved and removed from its row's menu and added with +.
// Edits change the draft, which saves like the rest of the form.

/// The Agent card's first row while the bot runs on one of its fallbacks (`step`).
struct FallbackBanner: View {
    let bot: Bot
    let step: AgentStep
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(spacing: 10) {
            AgentIcon(registry: model.agentRegistry(step.agent), size: 18)
            // The phrase is translated before its names go in: a login profile named "Work while traveling" stays whole.
            Text(bot.stepBannerPhrase(name: model.loginName).map(model.filled) ?? "")
                .font(.subheadline)
                .foregroundStyle(Palette.text)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button(L10n.tr("Switch back")) { model.switchBack(bot.id) }
                .buttonStyle(.secondary)
                .disabled(model.isOffline)
        }
    }
}

/// The fallbacks (a header with ⓘ and +, a row per fallback, the caption). Each fallback is picked in place like the
/// bot's own agent, and moved or removed from its menu.
struct FallbackList: View {
    @Binding var draft: BotDraft
    /// The saved bot: the fallback it's on and the agents resting.
    let bot: Bot?
    /// Thread settings', after the threads' own agent.
    var threads = false
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The step + just added: it opens on its pickers.
    @State private var added: Int?
    /// Bumped when a move or removal renumbers the rows, so each starts afresh on the step now in its place.
    @State private var order = 0
    @State private var explaining = false
    @State private var explainingLogins = false

    private var key: WritableKeyPath<BotDraft, [BotFallback]?> { threads ? \.threadFallbacks : \.fallbacks }
    private var fallbacks: [BotFallback] { draft[keyPath: key] ?? [] }
    /// The chain's first agent: the threads' own with Thread settings on, else the bot's.
    private var head: AgentLogin { (threads ? draft.threadAgent?.login : nil) ?? draft.login }

    /// The chain's logins but step `i`'s, its first agent's included: a new step goes on one it doesn't have first. A login
    /// comes again on another model (the host keeps each login and model once).
    private func taken(but i: Int) -> [AgentLogin] {
        [head] + fallbacks.enumerated().filter { $0.offset != i }.map(\.element.login)
    }

    /// The agents a new step can use: any, a login the chain has coming again on another model.
    private var choices: [Backend] { model.hello?.backends ?? [] }

    /// The chain's own login again, for another model on it (a plan that counts each model's usage apart): + offers it
    /// after the suggested logins. Nil for a custom command, or while the chain has that login on the agent's default
    /// model already (the host would drop the step): another model is then picked in a new row.
    private var again: LoginSeat? {
        let headModel = (threads ? draft.threadAgent.map(\.model) : nil) ?? draft.model
        let step = BotFallback(backend: head.backend, loginProfile: head.loginProfile)
        let chain = [BotFallback(backend: head.backend, loginProfile: head.loginProfile, model: headModel, modelOptions: [:])] + fallbacks
        guard head.backend != "custom", !chain.contains(where: step.sameStep),
              let agent = choices.first(where: { $0.id == head.backend }) else { return nil }
        return model.loginSeats([agent], on: head) { _ in [head.loginProfile] }.first
    }

    /// The chain's own agent's other signed-in logins: + offers them first, as Suggested.
    private var suggested: [LoginSeat] {
        guard let agent = model.hello?.backends.first(where: { $0.id == head.backend }) else { return [] }
        let logins = agent.suggestedLogins(taken: taken(but: fallbacks.count))
        return logins.isEmpty ? [] : model.loginSeats([agent], on: head) { _ in logins }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            header
            if fallbacks.isEmpty {
                Text(L10n.tr("No fallbacks yet.")).foregroundStyle(Palette.secondary).transition(.opacity)
            }
            // By place, not login: picking another agent keeps the row (and its open picker) where it is.
            ForEach(Array(fallbacks.indices), id: \.self) { i in
                // The chat's step; Thread settings' threads each run their own.
                // By its place: two steps on one login are two models.
                FallbackRow(fallback: step(i), number: i + 1, taken: taken(but: i), bot: bot, inUse: threads ? nil : bot?.agentStep?.step,
                            expanded: added == i) { menu(at: i) }
                    .id(order)
                    .transition(.opacity)
            }
            Text(L10n.tr(threads
                    ? "If {agent} runs out of usage or can't answer, threads carry on with the next one."
                    : "If {agent} runs out of usage or can't answer, the bot carries on with the next one. Chat, memory and workspace carry over.")
                .replacingOccurrences(of: "{agent}", with: model.backendName(head.backend)))
                .font(.caption)
                .foregroundStyle(Palette.secondary)
                .lineSpacing(2)
                .fixedSize(horizontal: false, vertical: true)
        }
        .codyncSheet(isPresented: $explaining) { FallbackInfoSheet() }
        .codyncSheet(isPresented: $explainingLogins) {
            FallbackInfoSheet(title: "Another login", text: "Another login of the same agent picks up the same session, so nothing of the conversation is lost.")
        }
    }

    private var header: some View {
        HStack(spacing: 4) {
            Text(L10n.tr(threads ? "Threads' fallbacks" : "Fallbacks")).foregroundStyle(Palette.text)
            IconButton("About fallbacks", systemImage: "info.circle") { explaining = true }
            Spacer(minLength: 8)
            if fallbacks.count < BotFallback.limit, !choices.isEmpty {
                if suggested.isEmpty, again == nil {
                    IconButton("Add fallback", systemImage: "plus") { add() }
                } else {
                    DropdownMenu(items: { addMenu }) {
                        Image(systemName: "plus")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Palette.secondary)
                            .frame(width: 36, height: 36)
                            .contentShape(Rectangle())
                    }
                    .padding(.vertical, -8)
                    .accessibilityLabel(L10n.tr("Add fallback"))
                }
            }
        }
    }

    /// + : the chain's own agent's other logins first, as Suggested (with why), then its own login again (another model,
    /// open on its pickers), then another agent.
    private var addMenu: [MenuItem] {
        let others = choices.contains { $0.id != head.backend }
        let suggestions = suggested.isEmpty ? [] : [MenuItem("Suggested", icon: "sparkles", enabled: false) {}]
            + suggested.map { seat in MenuItem(seat.name, verbatim: true) { add(seat.login) } }
            + [MenuItem("Why another login?", icon: "info.circle") { explainingLogins = true }]
        let own = again.map { seat in
            [MenuItem(seat.name, divider: !suggestions.isEmpty, verbatim: true) {
                append(BotFallback(backend: seat.login.backend, loginProfile: seat.login.loginProfile))
            }]
        } ?? []
        return suggestions + own + (others ? [MenuItem("Another agent", icon: "plus", divider: true) { add() }] : [])
    }

    /// + : a step on the first installed agent (another than the chain's own where there is one), on a login the chain
    /// doesn't have where it can, at the end, open on its pickers.
    private func add() {
        let agents = choices.filter { $0.id != head.backend }
        guard let agent = agents.first(where: { $0.available && $0.isEnabled })
            ?? choices.first(where: { $0.available && $0.isEnabled })
            ?? agents.first(where: \.available) ?? choices.first(where: \.available) ?? choices.first else { return }
        append(BotFallback.on(agent, taken: taken(but: fallbacks.count)))
    }

    /// A suggested step: the chain's own agent on another login, on the model it runs, so it picks up the same session.
    private func add(_ login: AgentLogin) {
        let own = threads ? draft.threadAgent : nil
        append(BotFallback(backend: login.backend, loginProfile: login.loginProfile, model: own?.model ?? draft.model,
                           modelOptions: own?.modelOptions ?? draft.modelOptions))
    }

    private func append(_ step: BotFallback) {
        added = fallbacks.count
        change { $0.append(step) }
    }

    /// Step `i` in the draft, for its row.
    private func step(_ i: Int) -> Binding<BotFallback> {
        Binding(get: { fallbacks.indices.contains(i) ? fallbacks[i] : BotFallback(backend: "") },
                set: { new in if draft[keyPath: key]?.indices.contains(i) == true { draft[keyPath: key]?[i] = new } })
    }

    private func menu(at i: Int) -> [MenuItem] {
        var items: [MenuItem] = []
        if i > 0 { items.append(MenuItem("Move up", icon: "arrow.up") { renumber { $0.swapAt(i, i - 1) } }) }
        if i < fallbacks.count - 1 { items.append(MenuItem("Move down", icon: "arrow.down") { renumber { $0.swapAt(i, i + 1) } }) }
        items.append(MenuItem("Remove", icon: "trash", destructive: true, divider: true) { renumber { $0.remove(at: i) } })
        return items
    }

    private func renumber(_ edit: (inout [BotFallback]) -> Void) {
        added = nil
        order += 1
        change(edit)
    }

    private func change(_ edit: (inout [BotFallback]) -> Void) {
        var list = fallbacks
        edit(&list)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { draft[keyPath: key] = list }
    }
}

/// One fallback: its place, its agent's login and model picked in place like the bot's own, whether it's resting or in
/// use, and its menu.
private struct FallbackRow: View {
    @Binding var fallback: BotFallback
    let number: Int
    /// The rest of the chain's logins.
    let taken: [AgentLogin]
    let bot: Bot?
    /// The step the bot runs on right now (1: its first fallback), which shows "In use"; nil where none does.
    let inUse: Int?
    let expanded: Bool
    let menu: () -> [MenuItem]
    @Environment(BotStore.self) private var model
    /// The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
    @State private var own: BotFallback?

    var body: some View {
        let choices = model.hello?.backends ?? []
        // Every agent's signed-in logins (one the chain has, on another model), with its own (and the one it had on an
        // agent before).
        let agents = model.loginSeats(choices, on: fallback.login) { backend in
            if backend.id == fallback.backend { return backend.logins(for: fallback.login) }
            if let own, backend.id == own.backend { return backend.logins(for: own.login) }
            return backend.stepLogins
        }
        let name = agents.first { $0.login == fallback.login }?.name ?? model.backendName(fallback.backend)
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 10) {
                Text(L10n.tr("\(number)")).font(.subheadline.monospacedDigit()).foregroundStyle(Palette.secondary)
                AgentModelPicker(backend: fallback.backend, loginProfile: fallback.loginProfile, selection: $fallback.model, options: $fallback.modelOptions, agents: agents,
                                 onAgentChange: { login in
                                     guard login.backend != fallback.backend else { return fallback.loginProfile = login.loginProfile }
                                     guard let next = choices.first(where: { $0.id == login.backend }) else { return }
                                     var step = BotFallback.on(next, taken: taken, own: own)
                                     own = step == own ? nil : own ?? fallback
                                     step.loginProfile = login.loginProfile
                                     fallback = step
                                 },
                                 expanded: expanded)
                if inUse == number {
                    Text(L10n.tr("In use"))
                        .font(.caption.weight(.medium))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Palette.bubbleUser, in: Capsule())
                }
                // A menu of one action (Remove, for the only fallback) shows as that action.
                if menu().count == 1, let only = menu().first {
                    IconButton(only.title, systemImage: only.icon ?? "trash") { only.action() }
                        .padding(.vertical, -8)
                } else {
                    DropdownMenu { menu() } label: {
                        Image(systemName: "ellipsis")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Palette.secondary)
                            .frame(width: 36, height: 36)
                            .contentShape(Rectangle())
                    }
                    // The 36pt target centered on the summary's first line.
                    .padding(.vertical, -8)
                    .accessibilityLabel("\(name) fallback actions")
                }
            }
            if let rest = bot?.rest(of: fallback.login) {
                Text(L10n.tr(rest.line)).font(.caption).foregroundStyle(Palette.secondary)
            }
        }
    }
}

/// ⓘ beside Fallbacks: what they do, and what they cost; and in +, why another login of the same agent comes first.
private struct FallbackInfoSheet: View {
    var title = "Fallbacks"
    var text = "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it recovers. A fallback that uses an API key costs money. An agent can come again on another model, for a plan that counts each model's usage apart (Claude Code on Opus, then on Sonnet)."

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title)
            CardForm {
                Text(L10n.tr(text))
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .background(Palette.background)
    }
}
