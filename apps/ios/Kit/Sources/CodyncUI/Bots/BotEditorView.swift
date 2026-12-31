import CodyncKit
import SwiftUI

public struct EditorRequest: Identifiable {
    public let id = UUID()
    public var draft: BotDraft

    public init(_ draft: BotDraft) { self.draft = draft }
}

/// Edit a bot in a modal (iPhone): the settings form plus Close / Save.
public struct BotEditorView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State var draft: BotDraft
    @State private var saving = false
    @State private var error: String?

    public init(draft: BotDraft) {
        _draft = State(initialValue: draft)
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Settings") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") { save() }
                        .disabled(!draft.isValid || saving || model.connection != .online)
                }
            }
            BotSettingsForm(draft: $draft, error: error)
        }
        .background(Palette.background)
        // A change made elsewhere (a bot that manages the team, another device) replaces each field not edited here.
        .onChange(of: draft.id.flatMap { model.bots[$0] }.map(BotDraft.init)) { base, fresh in
            if let base, let fresh { draft = draft.rebased(from: base, onto: fresh) }
        }
    }

    private func save() {
        guard draft.isValid, !saving, model.connection == .online else { return }
        saving = true
        error = nil
        Task {
            do {
                _ = try await model.save(draft.normalized(saved: draft.id.flatMap { model.bots[$0] }))
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
            saving = false
        }
    }
}

/// Bot settings, in sections in the Settings style (`CardSection`): what it is told and what runs it first.
/// `scrolls` is off where a surrounding view scrolls (the details sheet).
struct BotSettingsForm: View {
    @Binding var draft: BotDraft
    let error: String?
    var scrolls = true
    /// On the details sheet, whose Computer page has the computer's switch.
    var inDetails = false
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pickingFolder = false
    @State private var pickingAvatar = false
    @State private var viewingSkill: SkillRef?

    /// The saved bot, as the host has it now.
    private var bot: Bot? { draft.id.flatMap { model.bots[$0] } }

    var body: some View {
        Group {
            if scrolls {
                ScrollView { sections.padding(Space.s20) }
                    .scrollDismissesKeyboard(.interactively)
            } else {
                sections
            }
        }
        .font(.body)
        .background(Palette.background)
        .task { await model.refreshPlugins() }
        .codyncSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
        .codyncSheet(isPresented: $pickingFolder, stack: .own) {
            FolderPicker(start: draft.cwd.isEmpty ? model.hello?.home : draft.cwd) {
                draft.cwd = $0
                pickingFolder = false
            }
        }
    }

    private var instructions: some View {
        Field("Standing instructions", detail: "Rules that always apply. Put task-specific requests in the chat instead.") {
            TextField(L10n.tr("e.g. Reviews PRs. Never pushes without asking."), text: $draft.description, axis: .vertical)
                .lineLimit(3...8)
                .fieldBox()
        }
    }

    /// The bot's own agent and its permissions.
    private var ownAgent: some View {
        AgentSettingsRows(step: $draft.step, bot: bot, onAgentChange: { draft.setAgent($0) },
                          fast: Binding(get: { draft.fastMode ?? false }, set: { on in
                              withAnimation(Motion.reduced(Motion.fade, reduceMotion)) { draft.fastMode = on }
                          }), mode: $draft.mode, compaction: compaction, botSettings: bot == nil ? nil : $draft,
                          command: $draft.command, fallbacks: draft.fallbacks ?? [], place: .agent)
    }

    /// Thread settings, from a host that has it: its threads' agent and their permissions show under the switch once it's
    /// on, their fallbacks in a card of their own.
    @ViewBuilder private var threadSettings: some View {
        if draft.threadFallbacks != nil {
            CardSection("Threads", fold: "bot.threads") {
                SwitchRow("Thread settings", detail: "Threads run on an agent, model and fallbacks of their own, apart from the chat's.",
                          isOn: Binding(get: { draft.threadAgent != nil }, set: { on in
                              withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
                                  draft.setThreadSettings(on, backends: model.hello?.backends ?? [], options: model.changesThreadOptions)
                              }
                          }))
                if let agent = draft.threadAgent {
                    // Nothing is set once Thread settings is off.
                    AgentSettingsRows(step: Binding(get: { draft.threadAgent ?? agent }, set: { new in if draft.threadAgent != nil { draft.threadAgent = new } }),
                                      bot: bot, onAgentChange: { draft.setThreadAgent($0) },
                                      fast: threadOption(Binding(get: { draft.threadsFastMode }, set: { draft.threadFastMode = $0 })),
                                      mode: threadOption(Binding(get: { draft.threadsMode }, set: { draft.threadMode = $0 })),
                                      compaction: compaction.flatMap { _ in
                                          threadOption(Binding(get: { draft.threadsCompaction ?? .off }, set: { draft.threadCompaction = $0 }))
                                      }, place: .threads)
                        .transition(.opacity)
                }
            }
            if draft.threadAgent != nil { FallbackList(draft: $draft, bot: bot, threads: true).transition(.opacity) }
        }
    }

    /// The threads' Fast mode, permissions or compaction in their card, from a host that has them (`threadOptions`).
    private func threadOption<Value>(_ binding: Binding<Value>) -> Binding<Value>? {
        model.changesThreadOptions ? binding : nil
    }

    /// Only where the host summarizes this bot's chat (its bot says): in the model panel's bottom row.
    private var compaction: Binding<CompactionThreshold>? {
        guard bot?.compaction != nil, draft.compaction != nil else { return nil }
        return Binding(get: { draft.compaction ?? .off }, set: { draft.compaction = $0 })
    }

    /// The bot's one folder, on a host without projects: its own, or a project the user picks.
    @ViewBuilder private var folderPicker: some View {
        ValueRow("Workspace", detail: draft.cwd.isEmpty
                 ? "This bot has its own space for files. It can work in other folders when you ask."
                 : "This project is the default starting folder. The bot can work elsewhere when you ask.") {
            DropdownMenu {
                [
                    MenuItem("Own folder", selected: draft.cwd.isEmpty) {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { draft.cwd = "" }
                    },
                    MenuItem("Choose project folder…", selected: !draft.cwd.isEmpty) {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { pickingFolder = true }
                    },
                ]
            } label: {
                MenuValueLabel(draft.cwd.isEmpty ? L10n.tr("Own folder") : (draft.cwd as NSString).lastPathComponent)
            }
            .help(draft.cwd.isEmpty ? L10n.tr("A persistent workspace allocated for this bot") : draft.cwd)
        }
        // From a host that says, for any folder (one Codync made too).
        if let bot, bot.threadWorktrees != nil {
            GitStateRow(state: bot.gitState)
        }
    }

    private var sections: some View {
        VStack(alignment: .leading, spacing: Space.s32) {
            CardSection("Instructions", fold: "bot.instructions") { instructions }
            CardSection("Agent", fold: "bot.agent") { ownAgent }
                .animation(Motion.reduced(Motion.layout, reduceMotion), value: bot?.agentStep)
            // Only from a host that has fallbacks (its bots say).
            if draft.fallbacks != nil { FallbackList(draft: $draft, bot: bot) }
            threadSettings

            CardSection("Profile", fold: "bot.profile") {
                VStack(alignment: .leading, spacing: Space.s12) {
                    Button {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { pickingAvatar.toggle() }
                    } label: {
                        ValueRow("Avatar") {
                            CharacterAvatar(shape: draft.avatarShape, color: draft.avatarColor, size: 28, customIcon: draft.id.flatMap { model.icons["bot:\($0)"] })
                                .frame(width: 40, height: 40)
                                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(40), style: .continuous))
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.tr("Edit Bot avatar"))
                    if pickingAvatar {
                        VStack(spacing: Space.s16) {
                            AvatarPicker(shape: $draft.avatarShape, color: $draft.avatarColor)
                            if let id = draft.id { CustomIconEditor(target: "bot:\(id)") }
                        }
                            .transition(.opacity.combined(with: .move(edge: .top)))
                    }
                }
                Field("Name") {
                    TextField(L10n.tr("Name"), text: $draft.name).fieldBox()
                }
                if let bot, let creator = bot.createdBy {
                    ValueRow("Created by", value: "\(model.bots[creator]?.name ?? L10n.tr("A bot")) · \(AppFormat.date(Date(milliseconds: bot.createdAt)))")
                }
            }

            CardSection("Workspace", fold: "bot.workspace") {
                ValueRow("Computer") {
                    Text(model.hostName).lineLimit(1)
                }
                if model.hello?.projects == true {
                    BotProjects(draft: $draft, bot: bot)
                } else {
                    folderPicker
                }
                // Only in a project folder in a git repository (a bot's own folder keeps all its work in one place),
                // from a host that has the setting.
                if model.hello?.projects != true, bot?.gitRepo == true, bot?.managedWorkspace == false, let worktrees = draft.threadWorktrees {
                    SwitchRow("Worktree per thread", detail: "Threads that work at once in this repository each get their own branch.",
                              isOn: Binding(get: { worktrees }, set: { draft.threadWorktrees = $0 }))
                }
            }

            if let bot, let sandbox = bot.sandbox { BotSandboxSection(bot: bot, sandbox: sandbox) }

            BotLimits(draft: $draft, unlimitedThreads: model.hello?.unlimitedThreads == true,
                      mostThreads: model.hello?.maxThreadsLimit ?? Bot.olderMaxThreads)

            // Under Projects, when the default project has agent config (or it is on), from a host that says.
            if model.hello?.projects == true, let bot, let settings = bot.projectSettings {
                ProjectAgentSettings(bot: bot, settings: settings).transition(.opacity)
            }

            CardSection("Activity", fold: "bot.activity") {
                SwitchRow("Notifications", detail: "Get notified when this bot finishes or needs you",
                          isOn: Binding(get: { draft.notify ?? true }, set: { draft.notify = $0 }).animation(Motion.layout))
                if draft.notify ?? true, model.hello?.notificationLevels == true {
                    ValueRow("Notification level") {
                        ChoicePicker(selection: $draft.notificationLevel,
                                     options: [(id: NotificationLevel?.none, label: "Follow device")]
                                         + NotificationLevel.botLevels.map { (id: $0, label: $0.label) },
                                     detail: { $0?.detail ?? "Each device's own setting" })
                    }
                    .transition(.opacity)
                }
                if let screen = model.screen, !inDetails {
                    SwitchRow("Use the computer", detail: screen.computerUseNote,
                              isOn: Binding(get: { draft.computer ?? false }, set: { draft.computer = $0 }))
                        .disabled(screen.computerUseImpossible && draft.computer != true)
                }
                if let browser = model.hello?.browser, !inDetails {
                    BrowserSwitch(browser: browser, isOn: Binding(get: { draft.browser ?? false }, set: { draft.browser = $0 }))
                }
                // Only from a host that has it (its bots say).
                if model.bots.values.contains(where: { $0.manageTeam != nil }) {
                    SwitchRow("Manage the team", detail: "Let this bot create bots and change any bot's setup, its own included. The bots it creates can too.",
                              isOn: Binding(get: { draft.manageTeam ?? false }, set: { draft.manageTeam = $0 }))
                }
                // Each only where it applies: the computer is in a network, cloud assistants are on.
                if draft.offeredToNetwork != nil, model.network?.joined == true {
                    SwitchRow("Offered to the network", detail: "Bots on your other computers can see and message this bot.",
                              isOn: Binding(get: { draft.offeredToNetwork ?? true }, set: { draft.offeredToNetwork = $0 }))
                }
                if draft.reachableByAssistants != nil, model.network?.assistants == true {
                    SwitchRow("Reachable by cloud assistants", detail: "ChatGPT or Claude in your Codync account can see and message this bot.",
                              isOn: Binding(get: { draft.reachableByAssistants ?? true }, set: { draft.reachableByAssistants = $0 }))
                }
                if let on = draft.harnessMcp {
                    let hint = on ? nil : model.hello?.backends.first { $0.id == draft.backend }?.agentMcpOffHint
                    SwitchRow("Use the agent's MCP servers", detail: hint ?? "Off asks the agent to skip servers from its account, plugins and settings where supported. Codync connectors stay available.",
                              isOn: Binding(get: { draft.harnessMcp ?? true }, set: { draft.harnessMcp = $0 }))
                }
            }

            PluginToggles(
                title: "Connectors",
                empty: "No connectors yet. Add GitHub, Linear, Notion and more from Marketplace.",
                items: model.installedConnectors.map { ($0.id, $0.name, $0.command ?? $0.url ?? "") },
                selection: Binding(get: { draft.connectors ?? [] }, set: { draft.connectors = $0 })
            )
            PluginToggles(
                title: "Skills",
                empty: "No skills yet. Get some from Marketplace, or write your own.",
                items: model.installedSkills.map { ($0.id, $0.name, "") },
                selection: Binding(get: { draft.skills ?? [] }, set: { draft.skills = $0 }),
                info: { id in viewingSkill = model.installedSkills.first { $0.id == id }.map(SkillRef.init) }
            )
            if let error {
                Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: bot?.projectSettings == nil)
    }
}

/// A labeled input inside a section row: label (and an optional note) over the field.
struct Field<Content: View>: View {
    let label: String
    var detail: String?
    @ViewBuilder let content: Content

    init(_ label: String, detail: String? = nil, @ViewBuilder content: () -> Content) {
        self.label = label
        self.detail = detail
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.tr(label)).foregroundStyle(Palette.text)
                if let detail {
                    Text(L10n.tr(detail)).font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            content
        }
    }
}

/// An on/off row: title and a short note, the switch on the right.
struct SwitchRow: View {
    let title: String
    var detail: String?
    /// How many lines the note takes, where it isn't the app's own: that one always shows whole.
    var detailLines: Int?
    @Binding var isOn: Bool

    init(_ title: String, detail: String? = nil, detailLines: Int? = nil, isOn: Binding<Bool>) {
        self.title = title
        self.detail = detail
        self.detailLines = detailLines
        _isOn = isOn
    }

    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.tr(title)).foregroundStyle(Palette.text)
                if let detail {
                    Text(L10n.tr(detail)).font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                        .lineLimit(detailLines)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .toggleStyle(.codync)
    }
}

extension View {
    /// A rounded input box: the page color in a filled card, filled in an outlined one.
    func fieldBox(fill: Color? = nil) -> some View {
        modifier(FieldBox(fill: fill))
    }
}

private struct FieldBox: ViewModifier {
    let fill: Color?
    @Environment(\.cardStyle) private var cardStyle

    func body(content: Content) -> some View {
        content
            .textFieldStyle(.plain)
            .padding(.horizontal, Space.s14)
            .padding(.vertical, Space.s12)
            .background(fill ?? (cardStyle == .outlined ? Palette.surface : Palette.background),
                        in: RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
    }
}

extension BotDraft {
    /// The bot's own agent as a step of its chain. Setting it keeps the rest of the draft: another agent goes through `setAgent`.
    var step: BotFallback {
        get { BotFallback(backend: backend, loginProfile: loginProfile, model: model, modelOptions: modelOptions) }
        set { (model, modelOptions) = (newValue.model, newValue.modelOptions) }
    }

    /// A saved bot keeps a name; only a new one goes without (the host names it after its first conversations).
    var isValid: Bool { !name.trimmingCharacters(in: .whitespaces).isEmpty }

    /// What the host should get: the typed command only on a custom agent; on the built-in agent the bot already runs
    /// (`saved`), the bot's own command (#786); any other agent, none.
    func normalized(saved: Bot?) -> BotDraft {
        var d = self
        if d.backend != "custom" { d.command = d.backend == saved?.backend ? saved?.command : nil }
        return d
    }
}
