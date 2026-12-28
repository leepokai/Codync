import CodyncKit
import SwiftUI

// The bot's fallbacks in its settings (docs/features/agent-fallback.md), in order: each opens its model panel, which also
// removes it, is touched and held to drag it to another place, and is added with +.
// Edits change the draft, which saves like the rest of the form.

/// The Fallbacks card: ⓘ and + on its heading's line, a row per fallback, and what they do under it. Each fallback opens in
/// the model panel like the bot's own agent, where it is also removed, and is touched and held to drag it to another place
/// (VoiceOver: Move up / Move down).
struct FallbackList: View {
    @Binding var draft: BotDraft
    /// The saved bot: the fallback it's on and the agents resting.
    let bot: Bot?
    /// Thread settings', after the threads' own agent.
    var threads = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.displayScale) private var displayScale
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Each row's id, which stays with its step as it moves (a step has none of its own).
    @State private var ids: [UUID]
    /// The row whose model panel is open.
    @State private var opened: OpenStep?
    /// The step its panel removed: it goes once the panel has slid away, so the panel never empties in view.
    @State private var removing: UUID?
    /// The row held and dragged, and the order it makes.
    @State private var drag: RowDrag<UUID>?
    @State private var heights: [UUID: CGFloat] = [:]
    @State private var explaining = false
    @State private var explainingLogins = false

    private struct OpenStep: Identifiable { let id: UUID }

    /// Between two rows, with the hairline in its middle: a card's own.
    private static let spacing: CGFloat = Space.s14 * Space.s2

    init(draft: Binding<BotDraft>, bot: Bot?, threads: Bool = false) {
        _draft = draft
        self.bot = bot
        self.threads = threads
        let count = (threads ? draft.wrappedValue.threadFallbacks : draft.wrappedValue.fallbacks)?.count ?? 0
        _ids = State(initialValue: (0..<count).map { _ in UUID() })
    }

    private var key: WritableKeyPath<BotDraft, [BotFallback]?> { threads ? \.threadFallbacks : \.fallbacks }
    private var fallbacks: [BotFallback] { draft[keyPath: key] ?? [] }
    /// The chain's first agent: the threads' own with Thread settings on, else the bot's.
    private var head: BotFallback { (threads ? draft.threadAgent : nil) ?? draft.step }

    /// The chain's steps but step `i`'s, its first agent's included: a login comes again on another model (the host keeps
    /// each login and model once).
    private func taken(but i: Int) -> [BotFallback] {
        [head] + fallbacks.enumerated().filter { $0.offset != i }.map(\.element)
    }

    /// What + offers (`BotFallback.addChoices`), from the lists the rows and the head's load.
    private var choices: [FallbackChoice] {
        let chain = taken(but: fallbacks.count)
        return BotFallback.addChoices(model.hello?.backends ?? [], head: head, taken: chain) { model.models(for: $0) }
    }

    /// The step the chat runs on, by its login and model, so "In use" goes with it when it moves; Thread settings' threads
    /// each run their own.
    private var running: BotFallback? {
        threads ? nil : bot?.agentStep?.fallback
    }

    var body: some View {
        CardSection(threads ? "Threads' fallbacks" : "Fallbacks", footer: footer, fold: threads ? "bot.threadFallbacks" : "bot.fallbacks") {
            if fallbacks.isEmpty {
                Text(L10n.tr("No fallbacks yet.")).foregroundStyle(Palette.secondary).transition(.opacity)
            } else {
                rows
            }
            if !threads {
                SwitchRow("Let the bot change its fallbacks", detail: "It can set this list itself, for example when you ask it to.",
                          isOn: Binding(get: { draft.selfFallbacks ?? true }, set: { draft.selfFallbacks = $0 }))
            }
        } accessory: {
            controls
        }
        // A row dragged down doesn't pull the sheet down with it.
        .interactiveDismissDisabled(drag != nil)
        .sensoryFeedback(.impact, trigger: drag?.held) { _, held in held != nil }
        .sensoryFeedback(.selection, trigger: drag?.order) { old, new in old != nil && new != nil }
        // The form reset elsewhere (another device's save too): its rows start afresh, and a row held now is let go
        // where it was, so its drop can't reorder the old rows over the new list. An open panel's row is gone with them.
        .onChange(of: fallbacks.count) { _, count in
            guard ids.count != count else { return }
            ids = (0..<count).map { _ in UUID() }
            drag = nil
            opened = nil
        }
        .codyncSheet(item: $opened) { panel($0.id) }
        .codyncSheet(isPresented: $explaining) { FallbackInfoSheet() }
        .codyncSheet(isPresented: $explainingLogins) {
            FallbackInfoSheet(title: "Another login", text: "Another login of the same agent picks up the same session, so nothing of the conversation is lost.")
        }
    }

    private var footer: String {
        let several = fallbacks.count > 1
        let use = L10n.fill(L10n.tr(several ? "Used in this order when {agent} can't answer." : "Used when {agent} can't answer."),
                            ["agent": model.backendName(head.backend)])
        return several ? use + " " + L10n.tr("Touch and hold to reorder.") : use
    }

    /// The model panel of row `id`, on its step as the draft has it.
    @ViewBuilder private func panel(_ id: UUID) -> some View {
        if let i = ids.firstIndex(of: id) {
            FallbackPanel(fallback: step(i), taken: taken(but: i), bot: bot) {
                removing = id
                opened = nil
            }
            .onDisappear {
                if removing == id { remove(id) }
                removing = nil
            }
        }
    }

    @ViewBuilder private var controls: some View {
        IconButton("About fallbacks", systemImage: "info.circle") { explaining = true }
            .padding(.vertical, -Space.s8)
        let choices = choices
        if !choices.isEmpty {
            DropdownMenu(items: { addMenu(choices) }) {
                Image(systemName: "plus")
                    .font(.system(size: 18, weight: .medium))
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 36, height: 36)
                    .contentShape(Rectangle())
            }
            .padding(.vertical, -Space.s8)
            .accessibilityLabel(L10n.tr("Add fallback"))
        }
    }

    /// + : the chain's own agent's other logins first, as Suggested (with why), then each login on the model it would add
    /// (one whose list hasn't come can't be picked yet).
    private func addMenu(_ choices: [FallbackChoice]) -> [MenuItem] {
        let chain = taken(but: fallbacks.count)
        let suggested = choices.filter(\.suggested), others = choices.filter { !$0.suggested }
        let suggestions = suggested.isEmpty ? [] : [MenuItem("Suggested", icon: "sparkles", enabled: false) {}]
            + suggested.map { c in addItem(c, detail: []) { append(c.step, open: false) } }
            + [MenuItem("Why another login?", icon: "info.circle") { explainingLogins = true }]
        return suggestions + others.enumerated().map { i, c in
            // A login the chain has says the model it would add.
            let adds = c.unknown ? L10n.tr("Model list not loaded")
                : chain.contains(where: { $0.login == c.step.login })
                ? model.models(for: c.step.login)?.models.first { $0.id == c.step.model }?.label ?? L10n.tr("Default") : nil
            return addItem(c, detail: [adds].compactMap(\.self), divider: i == 0 && !suggestions.isEmpty) { append(c.step, open: true) }
        }
    }

    /// One agent of +'s menu: its logo and name, with `detail` and, for an agent signed in more than once, its login under it.
    private func addItem(_ choice: FallbackChoice, detail: [String], divider: Bool = false, add: @escaping () -> Void) -> MenuItem {
        let step = choice.step
        let several = model.hello?.backends.first { $0.id == step.backend }.map { $0.stepLogins.count > 1 } ?? false
        let account = several ? model.seat(of: step.login).account : nil
        let lines = detail + [account].compactMap(\.self)
        return MenuItem(model.backendName(step.backend), image: AgentIcon.menuImage(registry: model.agentRegistry(step.backend), in: colorScheme, scale: displayScale),
                        divider: divider, verbatim: true, detail: lines.isEmpty ? nil : lines.joined(separator: " · "), enabled: !choice.unknown, action: add)
    }

    private func append(_ step: BotFallback, open: Bool) {
        let id = UUID()
        ids.append(id)
        change { $0.append(step) }
        if open { opened = OpenStep(id: id) }
    }

    /// A row per step, in the order being dragged while one is held; by its id, not its login: picking another agent keeps
    /// the row (and its open panel) where it is.
    private var rows: some View {
        let shown = ids.count == fallbacks.count ? drag?.order ?? ids : []
        return VStack(alignment: .leading, spacing: Self.spacing) {
            ForEach(Array(shown.enumerated()), id: \.element) { place, id in
                if let i = ids.firstIndex(of: id) {
                    let held = drag?.held == id
                    AgentRow(agent: model.shown(fallbacks[i], bot: bot), inUse: running.map(fallbacks[i].sameStep) ?? false) {
                        opened = OpenStep(id: id)
                        Analytics.shared.capture(.agentPanelOpened(threads ? .threadFallback : .fallback))
                    }
                        // Held, the row is off: the finger lifting at the drop is not its tap.
                        .disabled(drag != nil)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { heights[id] = $0 }
                        .overlay(alignment: .top) {
                            if place > 0, !held { Hairline().offset(y: -Self.spacing / 2) }
                        }
                        .background {
                            if held { RoundedRectangle(cornerRadius: Radius.m).fill(Palette.surface).padding(-Space.s12) }
                        }
                        .scaleEffect(held ? 1.03 : 1)
                        .shadow(color: held ? Palette.shadow : .clear, radius: 12, y: 4)
                        .offset(y: held ? drag?.offset ?? 0 : 0)
                        .zIndex(held ? 1 : 0)
                        // The held row follows the finger as it is; the others make way.
                        .transaction { if held { $0.animation = nil } }
                        .gesture(LongPressDrag(enabled: fallbacks.count > 1, lift: { lift(id) }, move: { moveHeld(to: $0) }, end: { drop($0) }))
                        .accessibilityActions {
                            if place > 0 { Button(L10n.tr("Move up")) { shift(id, by: -1) } }
                            if place < shown.count - 1 { Button(L10n.tr("Move down")) { shift(id, by: 1) } }
                        }
                        .transition(.opacity)
                }
            }
        }
    }

    private func lift(_ id: UUID) {
        drag = RowDrag(order: ids, held: id, heights: heights, spacing: Self.spacing)
    }

    private func moveHeld(to travel: CGFloat) {
        guard var next = drag else { return }
        let traded = next.move(to: travel)
        withAnimation(traded ? Motion.reduced(Motion.layout, reduceMotion) : nil) { drag = next }
    }

    /// Let go (`true`): the rows take the order dragged; cancelled, they go back.
    private func drop(_ released: Bool) {
        if released, let order = drag?.order, order != ids { reorder(order, via: .drag) }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { drag = nil }
    }

    /// VoiceOver's Move up / Move down: one place.
    private func shift(_ id: UUID, by offset: Int) {
        guard let at = ids.firstIndex(of: id), ids.indices.contains(at + offset) else { return }
        var next = ids
        next.swapAt(at, at + offset)
        reorder(next, via: .accessibility)
    }

    /// The steps in the rows' new order.
    private func reorder(_ order: [UUID], via: AnalyticsEvent.ReorderVia) {
        guard let next = FallbackRowOrder(ids: ids, steps: fallbacks).reordered(order) else { return }
        ids = next.ids
        change { $0 = next.steps }
        Analytics.shared.capture(.fallbackReordered(via: via))
    }

    private func remove(_ id: UUID) {
        guard let next = FallbackRowOrder(ids: ids, steps: fallbacks).removing(id) else { return }
        ids = next.ids
        change { $0 = next.steps }
        Analytics.shared.capture(.fallbackRemoved(left: next.steps.count))
    }

    /// Step `i` in the draft, for its row.
    private func step(_ i: Int) -> Binding<BotFallback> {
        Binding(get: { fallbacks.indices.contains(i) ? fallbacks[i] : BotFallback(backend: "") },
                set: { new in if draft[keyPath: key]?.indices.contains(i) == true { draft[keyPath: key]?[i] = new } })
    }

    private func change(_ edit: (inout [BotFallback]) -> Void) {
        var list = fallbacks
        edit(&list)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { draft[keyPath: key] = list }
    }
}

/// A fallback's model panel: its agent's login, model and settings, and Remove fallback at its bottom.
private struct FallbackPanel: View {
    @Binding var fallback: BotFallback
    /// The rest of the chain's steps.
    let taken: [BotFallback]
    let bot: Bot?
    let remove: () -> Void
    @Environment(BotStore.self) private var model
    /// The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
    @State private var own: BotFallback?

    var body: some View {
        let seats = seats
        ModelPanel(backend: fallback.backend, loginProfile: fallback.loginProfile, model: $fallback.model, options: $fallback.modelOptions,
                   seats: seats, pickSeat: pick, resting: bot?.resting ?? [],
                   unavailable: Set(seats.map(\.login).filter { $0 != fallback.login && landing($0) == .unknown }),
                   taken: Set(taken.filter { $0.login == fallback.login }.map { BotFallback.chainModel($0.model) ?? "" }), remove: remove)
    }

    /// What picking a login makes of this step: its own model there, or one no other step runs on it.
    private func landing(_ login: AgentLogin) -> FallbackLanding {
        BotFallback.landing(on: login, taken: taken, models: model.models(for: login),
                            keep: login.backend == fallback.backend ? fallback : own?.backend == login.backend ? own : nil)
    }

    /// Every agent's signed-in logins but those whose models all run in other steps, with its own (and the one it had on
    /// an agent before).
    private var seats: [LoginSeat] {
        model.loginSeats(model.hello?.backends ?? [], on: fallback.login) { backend in
            let logins = backend.id == fallback.backend ? backend.logins(for: fallback.login)
                : own.map { backend.id == $0.backend ? backend.logins(for: $0.login) : backend.stepLogins } ?? backend.stepLogins
            return logins.map { AgentLogin(backend: backend.id, loginProfile: $0) }
                .filter { $0 == fallback.login || landing($0) != .used }.map(\.loginProfile)
        }
    }

    private func pick(_ login: AgentLogin) {
        guard case let .step(step) = landing(login) else { return }
        if login.backend != fallback.backend { own = own?.backend == login.backend ? nil : own ?? fallback }
        fallback = step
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
