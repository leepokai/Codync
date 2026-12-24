import CodyncKit
import SwiftUI

/// Models come from the selected computer's agent, never a bundled provider list.
/// The summary expands into one searchable agent/model picker and its settings.
struct AgentModelPicker: View {
    let backend: String
    /// The login profile its models are listed for; nil for the default login.
    var loginProfile: String?
    @Binding var selection: String?
    /// The selected model's settings (effort, fast…); they belong to one model.
    @Binding var options: [String: String]
    /// Nil when picking a fallback's model: the bot's own Fast mode applies to it, and no session restarts.
    var fastMode: Binding<Bool>?
    /// The saved bot: whether its own sessions offer Fast mode, and why the agent refused it.
    var bot: Bot?
    /// Each agent once per login; picking one sets both.
    var agents: [LoginSeat] = []
    var onAgentChange: ((AgentLogin) -> Void)?
    var command: Binding<String?>?
    var installHint: String?
    var restLine: String?
    /// The mode the bot works in (its permissions, `ModeMenu`); nil for a fallback's or the threads' agent, which run
    /// in the bot's. With `botId`, the computer may add permission modes that belong to this one bot (Turbo).
    var mode: Binding<String?>?
    var botId: String?
    /// When the bot's chat is summarized, where Codync can do it (the bot's own agent only).
    var compaction: Binding<CompactionThreshold>?
    /// The bot's own settings, for its cache switches in the summarizing menu (`CacheSwitch`; the bot's own agent only).
    var botSettings: Binding<BotDraft>?
    /// Starts open on its choices (a fallback just added).
    var expanded = false
    /// Logins listed but not to be picked now: their model list hasn't come, and their default model runs elsewhere.
    var unavailable: Set<AgentLogin> = []
    /// Models not to be picked ("" the agent's default): the chain's other steps run them on this login.
    var taken: Set<String> = []
    /// Whether the chat runs on this step now: "In use", at the end of the summary or, where that would leave the names no room, under it.
    var inUse = false
    private enum Stage { case closed, agents, models, settings }
    /// A row of the agent or model list.
    private struct Choice: Identifiable {
        let id: String
        let name: String
        let on: Bool
        var note: String?
        /// The provider named above it.
        var heading: String?
        let pick: () -> Void
    }
    @State private var stage = Stage.closed
    @State private var query = ""
    /// Local text for the custom-model field so typing through a blocked value doesn't overwrite the draft or lock edits.
    @State private var typed = ""
    @Environment(BotStore.self) private var store
    @State private var models = AgentModelCatalog()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var adding: Backend?

    private var modelChoices: [AgentModels.Choice] { AgentModels.choices(models.catalog, selection: selection) }

    private var value: Binding<String> {
        Binding(
            get: { AgentModels.listValue(models.catalog, model: selection) },
            set: {
                let model = $0.isEmpty ? nil : $0
                guard model != selection else { return }
                selection = model
                options = [:]
            }
        )
    }

    /// Settings the selected model offers.
    private var selectedModel: AgentModels.Model? { AgentModels.selected(models.catalog, model: selection) }

    private var modelOptions: [AgentModels.Option] { AgentModels.settings(models.catalog, model: selection) }

    private var showsFastMode: Bool {
        guard let fastMode else { return false }
        return AgentModels.showsFast(models.catalog, backend: backend, on: fastMode.wrappedValue, bot: bot)
    }

    private var current: AgentLogin { AgentLogin(backend: backend, loginProfile: loginProfile) }
    private var agentName: String { agents.first { $0.login == current }?.name ?? BackendInfo.name(backend) }
    private var modelName: String { value.wrappedValue.isEmpty ? L10n.tr("Default") : models.catalog?.chipName(value.wrappedValue) ?? value.wrappedValue }
    private var summary: String {
        let settings = modelOptions.compactMap { option in
            // The effort names the level in use, as its row does.
            option.isReasoning && !option.values.isEmpty ? option.values[option.restingLevel(options[option.id])].name
                : option.values.first { $0.id == (options[option.id] ?? option.default) }?.name
        }.map { L10n.tr($0) }
        let permissions = mode.map { ModeChoice.choices(mode: $0.wrappedValue, catalog: models.modeCatalog).selected.shownLabel }
        return ([agentName, modelName] + settings + (fastMode?.wrappedValue == true ? [L10n.tr("Fast")] : []) + [permissions].compactMap(\.self))
            .joined(separator: " · ")
    }

    private func open(_ next: Stage) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { query = ""; stage = next }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            Button { open(stage == .closed ? .models : .closed) } label: {
                HStack(spacing: Space.s6) {
                    WordsRow(spacing: Space.s8) {
                        Text(summary).font(.subheadline).lineLimit(2)
                            .contentTransition(.opacity)
                            .animation(Motion.reduced(Motion.fade, reduceMotion), value: summary)
                    } beside: {
                        if inUse {
                            Text(L10n.tr("In use"))
                                .font(.caption.weight(.medium))
                                .padding(.horizontal, Space.s8)
                                .padding(.vertical, Space.s2)
                                .background(Palette.bubbleUser, in: Capsule())
                        }
                    }
                    Image(systemName: stage == .closed ? "chevron.down" : "chevron.up").font(.caption)
                }
                .foregroundStyle(Palette.text)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(L10n.tr(stage == .closed ? "Collapsed" : "Expanded"))
            if stage != .closed {
                HStack {
                    if onAgentChange != nil {
                        Button { open(stage == .agents ? .settings : .agents) } label: { Text(agentName).lineLimit(1); Image(systemName: "chevron.down") }
                    }
                    Spacer(minLength: 0)
                    Button { open(stage == .models ? .settings : .models) } label: { Text(modelName).lineLimit(1); Image(systemName: "chevron.down") }
                }
                .font(.subheadline)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.text)
                if let restLine { Text(restLine).font(.caption).foregroundStyle(Palette.secondary) }
                if let installHint { Text(L10n.tr(installHint)).font(.caption).foregroundStyle(Palette.warning) }
                if backend == "custom", let command {
                    TextField(L10n.tr("ACP command, e.g. my-agent --acp"), text: Binding(get: { command.wrappedValue ?? "" }, set: { command.wrappedValue = $0.isEmpty ? nil : $0 }))
                        .plainTextInput().fieldBox()
                }
                if stage == .agents || stage == .models { searchResults }
                ForEach(modelOptions) { option in
                    if option.isReasoning {
                        ReasoningSlider(option: option, selection: Binding(get: { options[option.id] }, set: { options[option.id] = $0 }))
                    } else {
                    VStack(alignment: .leading, spacing: Space.s6) {
                        HStack {
                            Text(L10n.tr(option.name)).foregroundStyle(Palette.secondary)
                            Spacer(minLength: 0)
                            Button {
                                withAnimation(Motion.reduced(Motion.fade, reduceMotion)) { options[option.id] = nil }
                            } label: {
                                let fallback = option.values.first { $0.id == option.default }.map { L10n.tr($0.name) }
                                Text(L10n.tr("Default") + (fallback.map { " · \($0)" } ?? "") + (options[option.id] == nil ? " ✓" : ""))
                            }
                            .buttonStyle(.plain)
                        }.font(.caption)
                        ScrollView(.horizontal) {
                            SegmentedChoice(selection: Binding(get: { options[option.id] ?? option.default ?? "" }, set: { options[option.id] = $0 }),
                                            options: option.values.map { ($0.id, $0.name) })
                                .frame(minWidth: CGFloat(option.values.count) * 65)
                        }.scrollIndicators(.hidden)
                    }
                }
                }
                if showsFastMode, let fastMode {
                    SwitchRow("Fast mode", detail: bot?.fastModeRefusal, isOn: fastMode)
                }
                PanelMenus(compaction: compaction, bot: bot, botSettings: botSettings, mode: mode, catalog: models.modeCatalog)
                if let error = selectedModel?.optionsError { Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.warning) }
                if let failure = models.failure { Text(L10n.tr(failure)).font(.caption).foregroundStyle(Palette.warning) }
                if fastMode != nil {
                    Text(L10n.tr("Changing the model starts a new agent session. Chat history is kept."))
                        .font(.caption).foregroundStyle(Palette.secondary)
                }
            }
        }
        .task(id: models.key(store, backend: backend, loginProfile: loginProfile, botId: botId)) {
            await models.load(store, backend: backend, loginProfile: loginProfile, botId: botId, animation: Motion.reduced(Motion.fade, reduceMotion))
        }
        .codyncSheet(item: $adding) { AgentSheet(initial: $0, opensLogins: true, loginProfile: loginProfile) }
        .onAppear {
            typed = value.wrappedValue
            if expanded, stage == .closed { stage = .settings }
        }
        .onChange(of: value.wrappedValue) { _, new in if typed != new { typed = new } }
        .onChange(of: current) { _, _ in typed = value.wrappedValue }
    }

    private var searchResults: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            HStack(spacing: Space.s6) {
                if stage == .models, onAgentChange != nil {
                    IconButton("Back", systemImage: "chevron.left") { open(.agents) }
                }
                TextField(L10n.tr(stage == .agents ? "Search agents" : "Search models"), text: $query).plainTextInput()
                refreshControl
            }
            let found = stage == .agents ? agentChoices.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
                : modelChoiceRows
            let choices = found + (stage == .agents ? addLoginChoice : [])
            ScrollView {
                VStack(spacing: Space.s2) {
                    ForEach(choices) { choice in
                        if let heading = choice.heading { ProviderHeading(name: heading).padding(.horizontal, Space.s6).scrollEdgeBlur() }
                        Button(action: choice.pick) {
                            HStack {
                                Text(choice.name).lineLimit(2)
                                Spacer(minLength: 0)
                                if let note = choice.note { Text(L10n.tr(note)).font(.caption).foregroundStyle(Palette.secondary) }
                                if choice.on {
                                    Image(systemName: "checkmark").font(.caption)
                                }
                            }
                            .foregroundStyle(choice.note == nil ? Palette.text : Palette.secondary)
                            .padding(.vertical, Space.s10).padding(.horizontal, Space.s6)
                            .contentShape(Rectangle())
                        }.buttonStyle(.plain).disabled(choice.note != nil).scrollEdgeBlur()
                    }
                    if found.isEmpty { Text(L10n.tr("No results")).font(.caption).foregroundStyle(Palette.secondary) }
                }
            }
            .scrollEdges()
            .frame(maxHeight: 180)
            if stage == .models, backend == "custom" || (!models.loading && models.catalog?.models.isEmpty != false) {
                let typedKey = BotFallback.chainModel(typed) ?? ""
                let currentKey = BotFallback.chainModel(value.wrappedValue) ?? ""
                let blocked = typedKey != currentKey && taken.contains(typedKey)
                TextField(L10n.tr("Default"), text: Binding(
                    get: { typed },
                    set: { next in
                        typed = next
                        let key = BotFallback.chainModel(next) ?? ""
                        guard key == currentKey || !taken.contains(key) else { return }
                        value.wrappedValue = next
                    }
                )).plainTextInput().fieldBox()
                if blocked {
                    Text(L10n.tr("Already in this list")).font(.caption).foregroundStyle(Palette.secondary)
                }
            }
        }
    }

    private var agentChoices: [Choice] {
        agents.map { seat in
            Choice(id: "\(seat.login.backend)/\(seat.login.loginProfile ?? "")", name: seat.name, on: seat.login == current,
                   note: unavailable.contains(seat.login) ? "Model list not loaded" : nil) {
                if seat.login != current { onAgentChange?(seat.login) }
                open(.models)
            }
        }
    }

    /// The list ends with "Add login profile…" for an agent that has login profiles.
    private var addLoginChoice: [Choice] {
        guard let addsLoginTo = store.hello?.backends.first(where: { $0.id == backend && $0.loginProfiles != nil }) else { return [] }
        return [Choice(id: "+", name: L10n.tr("Add login profile…"), on: false) { adding = addsLoginTo }]
    }

    private var modelChoiceRows: [Choice] {
        let found = modelChoices.filter { query.isEmpty || $0.matches(query) }
        let headings = AgentModels.headings(found)
        return found.map { model in
            let id = model.id
            return Choice(id: id, name: L10n.tr(model.name), on: id == value.wrappedValue,
                          note: id != value.wrappedValue && taken.contains(id) ? "Already in this list" : nil,
                          heading: headings[id]) { value.wrappedValue = id; open(.settings) }
        }
    }

    /// Loading and refresh share one fixed slot, so the row never grows for loading.
    private var refreshControl: some View {
        ZStack {
            IconButton(models.failure == nil ? "Refresh model list" : "Retry model list", systemImage: "arrow.clockwise") {
                models.retry += 1
            }
            .opacity(models.loading ? 0 : 1)
            .disabled(models.loading)
            .accessibilityHidden(models.loading)
            if models.loading {
                Spinner(size: 12)
                    .accessibilityLabel(L10n.tr("Loading available models"))
                    .transition(.opacity)
            }
        }
        .frame(width: 36, height: 36)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: models.loading)
    }
}

/// The provider of the models under it, in a list of an agent that has several.
struct ProviderHeading: View {
    let name: String

    var body: some View {
        Text(verbatim: name).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, Space.s10).padding(.bottom, Space.s2)
            .accessibilityAddTraits(.isHeader)
    }
}

private extension View {
    /// Rows fade out under either edge while there is more past it, into the card behind (the desktop's
    /// `.scroll-edges`); each row adds `scrollEdgeBlur()` to blur there too.
    func scrollEdges() -> some View { modifier(ScrollEdges()) }

    /// Blurs a row while an edge cuts it. A blur of the row itself, not a material over it, so nothing
    /// tints the edge and it washes into the card like the bot list's.
    func scrollEdgeBlur() -> some View {
        scrollTransition(.interactive) { content, phase in content.blur(radius: abs(phase.value) * 6) }
    }
}

private struct ScrollEdges: ViewModifier {
    @State private var more: Edge.Set = []
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Edge.Set.self) { geometry in
                var more: Edge.Set = []
                if geometry.visibleRect.minY > 1 { more.insert(.top) }
                if geometry.visibleRect.maxY < geometry.contentSize.height - 1 { more.insert(.bottom) }
                return more
            } action: { _, now in
                withAnimation(Motion.reduced(Motion.fade, reduceMotion)) { more = now }
            }
            .mask {
                VStack(spacing: 0) {
                    LinearGradient(gradient: Self.fade(more.contains(.top)), startPoint: .top, endPoint: .bottom).frame(height: 48)
                    Palette.black
                    LinearGradient(gradient: Self.fade(more.contains(.bottom)), startPoint: .bottom, endPoint: .top).frame(height: 48)
                }
            }
    }

    /// From the edge inward: nothing at the edge easing up to whole along a smoothstep, flat at both ends, so the fade
    /// has no visible start or end (a linear ramp shows a band); whole throughout when there is nothing past it.
    private static func fade(_ on: Bool) -> Gradient {
        Gradient(stops: (0...10).map { step in
            let t = Double(step) / 10
            return .init(color: Palette.black.opacity(on ? t * t * (3 - 2 * t) : 1), location: t)
        })
    }
}
