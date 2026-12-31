import CodyncKit
import SwiftUI

/// The model panel on a phone, as a sheet's body: a system navigation bar titled with the agent in use and its login
/// (the title's menu picks among the agents' logins and adds a login profile to an agent that has them), Close, and
/// Search, which opens the system search field. Then the agent's models, the newest
/// ones first and the rest under "More models", each with what it's for and a check on the one in use; a typed ID the
/// agent doesn't list is offered as a model ID. Under them one card holds the model's effort (a slider) and its other
/// settings and Fast mode (where the agent has it), at its bottom when the chat is summarized in the middle (where
/// `compaction` can change it) and the permission control at the right (where `mode` can change it), then `notes`.
/// `status` (a chat or thread on a fallback, or on its own pick) sits on top; a resting login or model says when its usage
/// limit resets, or why it can't answer.
/// In a conversation (`pickModel`) another login in the title's menu only shows its models, and what runs changes once one
/// of them is picked, since a change ends the agent's session (#1605).
/// Picking a model keeps the panel open, so its settings can follow; another model starts without settings.
/// A bot's settings open it for each agent the bot runs on: a custom one's `command` is typed on top, and a fallback is
/// removed at the bottom (`remove`).
struct ModelPanel: View {
    let backend: String
    let loginProfile: String?
    @Binding var model: String?
    @Binding var options: [String: String]
    /// Fast mode, when this place can change it: shown where the agent offers it or it is on.
    var fast: Binding<Bool>?
    /// The saved bot, for whether its sessions offer Fast mode and the sizes its chat is summarized at; nil for a
    /// thread without one. Its id is sent with the model request when this panel changes that bot's permissions.
    var bot: Bot?
    /// The mode the bot works in (its permissions, `ModeMenu`), where this place can change it.
    var mode: Binding<String?>?
    /// The running turn still works in `mode` while the picked one waits for the next.
    var waiting: WaitingMode?
    /// When the bot's chat is summarized (`CompactionPicker`), where this place can change it.
    var compaction: Binding<CompactionThreshold>?
    /// The bot's own settings, where this place changes its cache switches (`CacheSwitch`, in the summarizing menu).
    var botSettings: Binding<BotDraft>?
    let seats: [LoginSeat]
    /// Takes a login picked in the title's menu at once (a settings form's).
    var pickSeat: (AgentLogin) -> Void = { _ in }
    /// A conversation's, instead of `pickSeat`: takes another login with the model picked on it.
    var pickModel: ((AgentLogin, ThreadSetup.Model) -> Void)?
    var notes: [(text: String, tone: Color)] = []
    var status: RunStatusRow?
    /// The rests of the chain's logins and models (`Bot.resting`), shown beside them.
    var resting: [AgentRest] = []
    /// A plan thread's: its permissions show as Read only, not a choice.
    var readOnly = false
    /// Fast mode, the summarizing and the permissions are shown as they are, not chosen here (the bot's own settings
    /// while a fallback runs): where they change.
    var locked: String?
    /// Explicit bot/thread id for scoped permission modes when different from `bot?.id` (e.g. an active thread's `task.thread`).
    var scopeBotId: String? = nil
    /// Logins listed but not to be picked now: their model list hasn't come, and their default model runs elsewhere.
    var unavailable: Set<AgentLogin> = []
    /// Models not to be picked ("" the agent's default): the chain's other steps run them on this login.
    var taken: Set<String> = []
    /// The command of a custom agent, where this place sets it.
    var command: Binding<String?>?
    /// Removes the fallback this panel is for.
    var remove: (() -> Void)?
    /// What the place that opened the panel reads again after a pull: its own Permissions' list.
    var refreshed: (() async -> Void)?
    @Environment(BotStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dismissModal) private var dismiss
    @State private var models = AgentModelCatalog()
    @State private var query = ""
    @State private var searching = false
    @State private var showsOlder = false
    @State private var adding: Backend?
    /// The login whose models show instead of the running one's (`pickModel`).
    @State private var looked: AgentLogin?

    /// How many models show before "More models": an agent lists its newest first.
    private static let newest = 6
    /// The room the models keep above their settings: about three of them.
    @ScaledMetric private var leastList: CGFloat = 160

    private var running: AgentLogin { AgentLogin(backend: backend, loginProfile: loginProfile) }
    private var browsed: AgentLogin? { looked == running ? nil : looked }
    /// Whose models show.
    private var current: AgentLogin { browsed ?? running }
    private var seat: LoginSeat? { seats.first { $0.login == current } }
    private var choices: [AgentModels.Choice] { AgentModels.choices(models.catalog, selection: browsed == nil ? model : nil) }
    /// The model in use, as the list has it; none of a browsed login's is.
    private var value: String? { browsed == nil ? AgentModels.listValue(models.catalog, model: model) : nil }
    private var selected: AgentModels.Model? { AgentModels.selected(models.catalog, model: model) }
    /// While `locked`, the bot's own agent's model list: Fast mode follows the bot's own setting.
    private var ownModels: AgentModels? {
        guard locked != nil, let bot else { return nil }
        return store.models(for: AgentLogin(backend: bot.backend, loginProfile: bot.loginProfile))
    }
    private var showsFast: Bool {
        guard let fast else { return false }
        if locked != nil, let bot {
            return AgentModels.showsFast(ownModels, backend: bot.backend, on: fast.wrappedValue, bot: bot)
        }
        return AgentModels.showsFast(models.catalog, backend: backend, on: fast.wrappedValue, bot: bot)
    }
    private var typed: String { query.trimmingCharacters(in: .whitespaces) }
    private var found: [AgentModels.Choice] {
        typed.isEmpty ? choices : choices.filter { $0.matches(typed) }
    }
    /// What's typed, offered as a model ID when nothing listed has it.
    private var custom: String? {
        typed.isEmpty || choices.contains(where: { $0.id == typed || $0.label == typed }) ? nil : typed
    }
    private func isTaken(_ id: String) -> Bool { id != value && taken.contains(BotFallback.chainModel(id) ?? "") }
    /// The models under "More models"; none while searching.
    private var older: [AgentModels.Choice] { typed.isEmpty ? Array(found.dropFirst(Self.newest)) : [] }
    private var shown: [AgentModels.Choice] {
        typed.isEmpty && !showsOlder ? Array(found.prefix(Self.newest)) : found
    }

    var body: some View {
        // In the stack `.codyncSheet` gives it.
        content
            .background(Palette.background)
            .navigationTitle(seat?.agent ?? current.backend) // interface-text-ok: an agent's name, or its id
            .navigationSubtitle(seat?.account ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarTitleMenu { agentMenu }
            .toolbar {
                ModalCloseItem { dismiss() }
                DefaultToolbarItem(kind: .search, placement: .topBarTrailing)
            }
            .searchable(text: $query, isPresented: $searching, prompt: L10n.tr("Search or enter a model ID"))
            .searchToolbarBehavior(.minimize)
            .plainTextInput()
            .showsSystemBar()
        .task(id: models.key(store, backend: current.backend, loginProfile: current.loginProfile, botId: scopedBotId)) { await load(refresh: false) }
        // The one in use is never folded away.
        .onChange(of: models.catalog == nil) { unfoldSelected() }
        .onAppear(perform: unfoldSelected)
        .onDisappear { if browsed != nil { Analytics.shared.capture(.agentBrowsed(.left)) } }
        .codyncSheet(item: $adding) { AgentSheet(initial: $0, opensLogins: true, loginProfile: current.loginProfile) }
    }

    private var content: some View {
        VStack(spacing: 0) {
            if !searching, let status { status.transition(.opacity) }
            if !searching, let waiting { waiting.row(models.modeCatalog).transition(.opacity) }
            if !searching, backend == "custom", let command {
                TextField(L10n.tr("ACP command, e.g. my-agent --acp"),
                          text: Binding(get: { command.wrappedValue ?? "" }, set: { command.wrappedValue = $0.isEmpty ? nil : $0 }))
                    .plainTextInput().fieldBox(fill: Palette.surface)
                    .padding(.horizontal, Space.s20).padding(.vertical, Space.s8)
            }
            // The settings stay in sight under the models, or scroll with them where a large text leaves no room for both.
            ViewThatFits(in: .vertical) {
                VStack(spacing: 0) {
                    list { EmptyView() }.frame(idealHeight: leastList)
                    // The models get what these leave; else the two would share the height evenly.
                    foot.layoutPriority(1)
                }
                list { foot }
            }
        }
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: searching)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: status?.text)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: waiting?.waits)
    }

    /// What stands under the models: their settings and the notes.
    @ViewBuilder private var foot: some View {
        // While searching, the list gets the room the keyboard leaves.
        if !searching {
            if browsed == nil { settings } else { switchHint }
            if !notes.isEmpty {
                VStack(alignment: .leading, spacing: Space.s6) {
                    ForEach(Array(notes.enumerated()), id: \.offset) { _, note in
                        Text(note.text).font(.caption).foregroundStyle(note.tone)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Space.s20).padding(.bottom, Space.s12)
            }
            if let remove { removal(remove) }
        }
    }

    /// Under a browsed login's models, in the place of the running one's settings: nothing has changed yet.
    private var switchHint: some View {
        // interface-text-ok: the name filled in is an agent's and its login's, or its id
        Text(L10n.fill(L10n.tr("Pick a model to switch to {name}."), ["name": seat?.name ?? current.backend]))
            .font(.subheadline).foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.s20).padding(.vertical, Space.s12)
    }

    /// Remove fallback, well under the settings card, so a finger off the effort's track never lands on it.
    private func removal(_ remove: @escaping () -> Void) -> some View {
        Button(role: .destructive, action: remove) {
            Text(L10n.tr("Remove fallback"))
                .foregroundStyle(Palette.danger)
                .padding(.horizontal, Space.s24)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, Space.s14).padding(.bottom, Space.s8)
        .accessibilityIdentifier("remove-fallback")
    }

    /// The agent in use, as the title's menu: the agents' logins, then adding a login profile to an agent that has them.
    @ViewBuilder private var agentMenu: some View {
        // Toggles, not a picker: the system menu then shows the login as a subtitle under the agent's name.
        ForEach(seats) { seat in
            Toggle(isOn: Binding(get: { seat.login == current }, set: { if $0, seat.login != current { pick(seat.login) } })) {
                Text(verbatim: seat.agent)
                let note = unavailable.contains(seat.login) ? L10n.tr("Model list not loaded") : resting.rest(of: seat.login)?.shortLine
                let subtitle = [seat.account, note].compactMap(\.self).joined(separator: " · ")
                if !subtitle.isEmpty { Text(verbatim: subtitle) }
            }
            .disabled(unavailable.contains(seat.login))
        }
        if let addsTo = store.hello?.backends.first(where: { $0.id == current.backend && $0.loginProfiles != nil }) {
            Divider()
            Button(L10n.tr("Add login profile"), systemImage: "plus") { adding = addsTo }
        }
    }

    private func list(@ViewBuilder foot: () -> some View) -> some View {
        ScrollView {
            LazyVStack(spacing: Space.s2) {
                let headings = AgentModels.headings(shown)
                ForEach(shown) { choice in
                    if let heading = headings[choice.id] { ProviderHeading(name: heading).padding(.horizontal, Space.s12) }
                    row(choice) { choose(choice.id) }
                }
                if !older.isEmpty {
                    Button {
                        withAnimation(Motion.reduced(Motion.fade, reduceMotion)) { showsOlder.toggle() }
                    } label: {
                        HStack(spacing: Space.s6) {
                            Text(showsOlder ? L10n.tr("Fewer models") : String(format: L10n.tr("More models (%d)"), older.count))
                            Image(systemName: showsOlder ? "chevron.up" : "chevron.down").font(.caption2)
                            Spacer(minLength: 0)
                        }
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                        .padding(.horizontal, Space.s12).frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                if let custom {
                    Button { choose(custom); query = "" } label: {
                        HStack(spacing: Space.s8) {
                            Image(systemName: "plus").font(.caption).foregroundStyle(Palette.secondary)
                            Text(custom).foregroundStyle(Palette.text).lineLimit(1)
                            Spacer(minLength: Space.s8)
                            Text(L10n.tr(isTaken(custom) ? "Already in this list" : "Model ID")).font(.caption).foregroundStyle(Palette.tertiary)
                        }
                        .padding(.horizontal, Space.s12).frame(minHeight: 52).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isTaken(custom))
                }
                if models.loading && models.catalog == nil {
                    Spinner(size: 14).frame(maxWidth: .infinity, minHeight: 44).accessibilityLabel(L10n.tr("Loading available models"))
                }
                if let empty {
                    Text(empty).font(.caption).foregroundStyle(Palette.tertiary).frame(maxWidth: .infinity, alignment: .leading).padding(Space.s12)
                }
            }
            .padding(.horizontal, Space.s8).padding(.bottom, Space.s8)
            foot()
        }
        .scrollIndicators(.hidden)
        .scrollDismissesKeyboard(.interactively)
        // Pull down: the computer reads the list from the agent again; the indicator stays until it has.
        .refreshable {
            await load(refresh: true)
            await refreshed?()
        }
    }

    /// Why reading the list failed (the list kept before stays above it), or why it shows nothing (more), once it has loaded.
    private var empty: String? {
        if models.loading { return nil }
        if let failure = models.failure { return L10n.tr(failure) }
        let listed = !(models.catalog?.models.isEmpty ?? true)
        if custom != nil || (listed && !found.isEmpty) { return nil }
        return listed ? L10n.tr("No results") : L10n.tr("This agent doesn't advertise a model list. Leave Default or enter a model ID.")
    }

    private func row(_ choice: AgentModels.Choice, pick: @escaping () -> Void) -> some View {
        let on = choice.id == value
        let about = models.catalog?.models.first { $0.id == choice.id }?.description
        let blocked = isTaken(choice.id)
        let note = blocked ? L10n.tr("Already in this list") : resting.rest(of: current, model: choice.id)?.shortLine
        return Button(action: pick) {
            HStack(spacing: Space.s12) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr(choice.name)).foregroundStyle(blocked ? Palette.secondary : Palette.text).lineLimit(1)
                    if let about, !about.isEmpty {
                        Text(about).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(2)
                    }
                }
                Spacer(minLength: Space.s8)
                if let note { Text(verbatim: note).font(.caption).foregroundStyle(Palette.tertiary) }
                Image(systemName: "checkmark").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).opacity(on ? 1 : 0)
            }
            .padding(.horizontal, Space.s12).padding(.vertical, Space.s10)
            .frame(minHeight: 52)
            .background(on ? Palette.bubbleAgent : .clear, in: RoundedRectangle(cornerRadius: Radius.m))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(blocked)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    /// The bot has cache switches this place changes (`CacheSwitch`): the card's bottom row shows for them alone too.
    private var showsSwitches: Bool { PanelMenus.showsSwitches(locked: locked, botSettings: botSettings, bot: bot) }

    /// The model's effort as a slider and its other settings as menus, then Fast mode, then at the bottom when the chat
    /// is summarized (middle) and the permission control (right): one card.
    @ViewBuilder private var settings: some View {
        let shownOptions = AgentModels.settings(models.catalog, model: model)
        if !shownOptions.isEmpty || selected?.optionsError != nil || mode != nil || readOnly || compaction != nil || showsSwitches || showsFast {
            VStack(alignment: .leading, spacing: Space.s12) {
                ForEach(shownOptions) { option in
                    if option.isReasoning {
                        ReasoningSlider(option: option, selection: Binding(get: { options[option.id] }, set: { options[option.id] = $0 }))
                    } else {
                        SettingLine(option.name) {
                            ChoicePicker(selection: Binding(get: { options[option.id] ?? option.default ?? "" }, set: { options[option.id] = $0 }),
                                         options: option.values.map { ($0.id, $0.name) })
                        }
                    }
                }
                if let error = selected?.optionsError { Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.warning) }
                if showsFast, let fast, locked != nil {
                    HStack {
                        Label(L10n.tr("Fast mode"), systemImage: "bolt").font(.subheadline).foregroundStyle(Palette.secondary)
                        Spacer(minLength: Space.s8)
                        Text(L10n.tr(fast.wrappedValue ? "Fast" : "Standard")).font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                    .frame(minHeight: 32)
                    .accessibilityElement(children: .combine)
                } else if showsFast, let fast {
                    Toggle(isOn: fast) {
                        Label(L10n.tr("Fast mode"), systemImage: "bolt").font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                    .toggleStyle(.codync)
                    .frame(minHeight: 32)
                    if let refusal = bot?.fastModeRefusal { Text(refusal).font(.caption).foregroundStyle(Palette.secondary) }
                }
                PanelMenus(compaction: compaction, bot: bot, botSettings: botSettings, mode: mode, readOnly: readOnly, catalog: models.modeCatalog,
                           modeName: waiting?.waits.name, locked: locked)
            }
            .padding(Space.s14)
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l))
            .padding(.horizontal, Space.s12).padding(.bottom, Space.s10)
        }
    }

    /// The bot whose permission menu this panel changes. A plan thread reads permissions as Read only and a fallback
    /// shows its own settings as they are (`locked`), so neither asks for bot-specific modes.
    private var scopedBotId: String? {
        guard mode != nil, !readOnly, locked == nil, browsed == nil else { return nil }
        return scopeBotId ?? bot?.id
    }

    private func load(refresh: Bool) async {
        await models.load(store, backend: current.backend, loginProfile: current.loginProfile, botId: scopedBotId, refresh: refresh, animation: Motion.reduced(Motion.fade, reduceMotion))
    }

    private func unfoldSelected() {
        if found.dropFirst(Self.newest).contains(where: { $0.id == value }) { showsOlder = true }
    }

    private func pick(_ login: AgentLogin) {
        guard pickModel != nil else { return pickSeat(login) }
        withAnimation(Motion.reduced(Motion.fade, reduceMotion)) {
            looked = login
            query = ""
            showsOlder = false
        }
    }

    private func choose(_ id: String) {
        guard id != value, !isTaken(id) else { return }
        withAnimation(Motion.reduced(Motion.fade, reduceMotion)) {
            if let browsed, let pickModel {
                let picked = id.isEmpty ? nil : id
                // The model it runs, on another login of its agent, keeps its settings.
                let keeps = browsed.backend == backend && AgentModels.listValue(models.catalog, model: model) == id
                pickModel(browsed, ThreadSetup.Model(id: picked, options: keeps ? options : [:]))
                looked = nil
                Analytics.shared.capture(.agentBrowsed(.picked))
                return
            }
            model = id.isEmpty ? nil : id
            options = [:]
        }
    }
}

/// The provider of the models under it, in a list of an agent that has several.
private struct ProviderHeading: View {
    let name: String

    var body: some View {
        Text(verbatim: name).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, Space.s10).padding(.bottom, Space.s2)
            .accessibilityAddTraits(.isHeader)
    }
}
