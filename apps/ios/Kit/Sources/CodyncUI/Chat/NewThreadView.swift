import CodyncKit
import SwiftUI

/// The page a thread starts from, pushed over the Threads list: the desktop's `ThreadStart`, a chat nothing was said
/// in yet. In the middle who it's with (the bot's avatar, or without a bot the agent's logo) and "New thread with …";
/// under it the chat's composer, its row holding the bot chip (the bots from `bots`, each on its own model, mode
/// and folder, then **No bot**), the folder chip and the model chip (the model panel; without a bot, with its
/// permission control). It opens on no bot on the computer `plain` that starts one that way, else on the lead bot.
/// The folder chip lists the bot's projects (its default first) and its own folder, or without a bot a folder of its
/// own (an older host: the computer's home folder), then Browse other folders: the folder picker, with the computer's recent folders and its folders to browse,
/// and with a bot its other computers that let it work in their files (the thread then works in a folder there). With a
/// bot the model chip picks the thread's model and its settings on the agent the bot's threads start on (with Thread
/// settings on its threads' agent); the bot's own setup stays. Without
/// a bot it runs on the agent and model the panel picks, at first the last such thread's on that computer in its
/// mode, else in the agent's Auto mode.
/// Text only: `startThread` takes no files. Sent, the page becomes the new thread's chat once it
/// has its thread, so Back goes to the list; with none within 10 seconds, the list, then the bot's details
/// (`openDetails`; a thread without a bot: nothing).
public struct NewThreadView: View {
    let bots: [RosterItem]
    /// The computer a thread without a bot starts on; nil where none can.
    let plain: BotStore?
    let store: (ComputerID) -> BotStore?
    let item: (_ computer: ComputerID, _ botId: String) -> RosterItem?
    let openDetails: (RosterItem) -> Void
    /// Goes to the started thread's bot's chat.
    let openChat: (RosterItem, WorkTask) -> Void
    @Environment(\.dismiss) private var dismiss
    /// The bot it's with; nil for no bot.
    @State private var with: BotReference?
    @State private var login: AgentLogin
    @State private var model: String?
    @State private var options: [String: String] = [:]
    /// Without a bot, the mode the last one started in, while on its agent; nil: the agent's Auto mode.
    @State private var approval: ThreadSetup.Approval?
    @State private var choosingModel = false
    /// The folder it works in, a full path; nil for the default (the bot's default project, or a folder of its own).
    @State private var folder: String?
    /// With a bot, a folder on another computer it works in instead (`folder` then isn't used).
    @State private var remote: RemoteFolder?
    /// The most room a folder's name gets in its chip, and a bot's.
    @ScaledMetric(relativeTo: .subheadline) private var folderRoom: CGFloat = 120
    @ScaledMetric(relativeTo: .subheadline) private var botRoom: CGFloat = 180
    @State private var browsing = false
    /// With a bot, the model picked for it; nil while none is, so it follows the model the bot's threads start on, even
    /// when that changes on another device.
    @State private var botPick: ThreadSetup.Model?
    @State private var error: String?
    /// The thread it started, shown in this page's place.
    @State private var started: ThreadTarget?

    /// One draft per computer for the new thread, whoever it's with.
    private static let draftKey = "thread/new"

    public init(bots: [RosterItem], plain: BotStore?, store: @escaping (ComputerID) -> BotStore?,
                item: @escaping (_ computer: ComputerID, _ botId: String) -> RosterItem?, openDetails: @escaping (RosterItem) -> Void,
                openChat: @escaping (RosterItem, WorkTask) -> Void) {
        self.bots = bots
        self.plain = plain
        self.store = store
        self.item = item
        self.openDetails = openDetails
        self.openChat = openChat
        _with = State(initialValue: plain == nil ? (bots.first(where: \.bot.lead) ?? bots.first)?.ref : nil)
        _login = State(initialValue: Self.defaultLogin(on: plain))
    }

    /// Claude Code where it's ready on `plain`, else the first agent that is (the desktop's); no agent without one.
    private static func defaultLogin(on plain: BotStore?) -> AgentLogin {
        let seats = plain?.readySeats(on: AgentLogin(backend: "")) ?? []
        return (seats.first { $0.login == AgentLogin(backend: "claude") } ?? seats.first)?.login ?? AgentLogin(backend: "")
    }

    /// The bot it's with; nil for no bot, or for one that went away with its computer.
    private var bot: RosterItem? { with.flatMap { ref in bots.first { $0.ref == ref } } }
    /// The computer it starts on: its bot's, or without one `plain`.
    private var target: BotStore? { with == nil ? plain : bot.flatMap { store($0.ref.computerId) } }
    /// Whether it can go: to its bot while that bot is here, else without a bot on an agent.
    private var ready: Bool { with == nil ? !login.backend.isEmpty && plain != nil : target != nil }

    public var body: some View {
        if let started, let store = store(started.of.ref.computerId) {
            ThreadChatView(botId: started.of.bot.id, task: started.task, openChat: { openChat(started.of, $0) })
                .environment(store)
        } else {
            page
        }
    }

    private var page: some View {
        intro
            .padding(.horizontal, Space.s24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Palette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { footer }
            .threadBar { EmptyView() }
            // A computer that starts threads without a bot came (or changed) while it's open: its own default agent.
            .onChange(of: plain?.computer.id) {
                login = Self.defaultLogin(on: plain)
                model = nil
                options = [:]
                approval = nil
                folder = nil
            }
            // Without a bot it starts on what the last one did on that computer (while that can still run), unless the
            // user picked already.
            .task(id: plain?.computer.id) {
                let initial = Self.defaultLogin(on: plain)
                guard let setup = await plain?.lastPlainThread(), let last = ThreadPick(last: setup), model == nil, options.isEmpty, login == initial
                else { return }
                login = last.login
                model = last.model.id
                options = last.model.options
                approval = setup.approval
            }
            // Another bot (or none) starts from its own folder and its threads' model.
            .onChange(of: with, initial: true) {
                folder = nil
                remote = nil
                botPick = nil
            }
    }

    /// Who it's with and "New thread with …", as the desktop's intro.
    @ViewBuilder private var intro: some View {
        let name = bot?.bot.name ?? (with == nil ? plain?.backendName(login.backend) : nil)
        VStack(spacing: Space.s14) {
            if let bot {
                BotAvatar(bot: bot.bot, size: 72, animated: false)
            } else if with == nil, let plain {
                AgentIcon(registry: plain.agentRegistry(login.backend), size: 56)
            }
            if let name {
                Text(L10n.tr("New thread with {name}").replacingOccurrences(of: "{name}", with: name))
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
            }
        }
    }

    /// The chat's composer on the computer it starts on (any shown while its bot is gone), and why it didn't go.
    @ViewBuilder private var footer: some View {
        if let box = target ?? plain ?? bots.lazy.compactMap({ store($0.ref.computerId) }).first {
            VStack(alignment: .leading, spacing: 0) {
                Composer(botId: bot?.bot.id ?? "", replyingTo: .constant(nil),
                         start: ComposerStart(draftKey: Self.draftKey, ready: ready, controls: AnyView(controls), send: send))
                    .environment(box)
                    // One draft per computer: another computer's box loads its own.
                    .id(box.computer.id)
                if let error {
                    Text(L10n.tr(error))
                        .font(.caption)
                        .foregroundStyle(Palette.danger)
                        .textSelection(.enabled)
                        .padding(.horizontal, Space.s24)
                        .padding(.bottom, Space.s8)
                }
            }
        }
    }

    /// What it runs on, in the box's row: who it's with, the folder, then the model; scrolled sideways where the row
    /// is too narrow for them, opening at who it's with (as Android's and the desktop's).
    private var controls: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s4) {
                withMenu
                if let box = target {
                    folderMenu(box)
                    if with == nil, let plain { modelChip(plain) } else if let bot { botModelChip(bot.bot, on: box) }
                }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    /// The folder it works in when none is picked: the bot's default project, else its own folder; without a bot nil,
    /// a folder of its own the computer makes, or on an older host its home folder.
    private func defaultFolder(_ box: BotStore) -> String? {
        if let bot { return bot.bot.projects?.first ?? bot.bot.cwd }
        return box.hello?.threadFolders == true ? nil : box.hello?.home
    }

    /// A folder on another computer as the chip and its row show it: `vps:app`.
    private static func remoteTitle(_ remote: RemoteFolder) -> String { "\(remote.computer):\(remote.path.folderName)" }

    /// The folder's name as the chip and its rows show it.
    private func folderTitle(_ path: String?) -> String {
        guard let path else { return L10n.tr("Own folder") }
        if let bot, path == bot.bot.cwd, bot.bot.managedWorkspace { return L10n.tr("Own folder") }
        return path.folderName
    }

    /// Where it works: the bot's projects and its own folder (without a bot, the default), the one picked, then Browse
    /// other folders.
    private func folderMenu(_ box: BotStore) -> some View {
        let fallback = defaultFolder(box)
        let picked = folder ?? fallback
        let listed: [String?] = bot.map { bot in
            var paths = bot.bot.projects ?? []
            if !paths.contains(bot.bot.cwd) { paths.append(bot.bot.cwd) }
            return paths
        } ?? [fallback]
        let rows = listed.map { path in
            MenuItem(folderTitle(path), icon: "folder", selected: remote == nil && picked == path, verbatim: true) {
                folder = path == fallback ? nil : path
                remote = nil
            }
        }
        let other: MenuItem? = if let remote {
            MenuItem(Self.remoteTitle(remote), icon: "network", selected: true, verbatim: true) {}
        } else {
            picked.flatMap { path in listed.contains(path) ? nil : MenuItem(path.folderName, icon: "folder", selected: true, verbatim: true) {} }
        }
        let title = remote.map(Self.remoteTitle) ?? folderTitle(picked)
        return DropdownMenu {
            rows + (other.map { [$0] } ?? []) + [MenuItem("Browse other folders", icon: "folder.badge.plus", divider: true) { browsing = true }]
        } label: {
            ChipLabel {
                Image(systemName: remote == nil ? "folder" : "network").font(.system(size: 12))
                // A folder's name keeps to a few words; the app's own ("Own folder") shows whole.
                Text(verbatim: title).frame(maxWidth: title == L10n.tr("Own folder") ? nil : folderRoom)
            }
        }
        .accessibilityLabel(L10n.tr("Workspace"))
        .accessibilityValue(title)
        .accessibilityIdentifier("thread-folder")
        .codyncSheet(isPresented: $browsing, stack: .own) {
            FolderPicker(start: picked ?? box.hello?.home, remote: remotePicking) { path in
                folder = path == fallback ? nil : path
                remote = nil
                browsing = false
            }
            .environment(box)
        }
    }

    /// With a bot, the picker also offers its other computers: picking a folder there has the thread work in it.
    private var remotePicking: RemotePicking? {
        bot.map { bot in
            RemotePicking(botId: bot.bot.id, picked: remote) { picked in
                remote = picked
                browsing = false
            }
        }
    }

    /// With a bot, the model it runs on in place of the one its threads start on; nil while it is that one.
    private var botModel: ThreadSetup.Model? {
        bot.flatMap { bot in botPick.flatMap { $0 == ThreadSetup.Model(of: bot.bot.threadsAgent) ? nil : $0 } }
    }

    /// With a bot, the model its chip shows and its panel edits: the one picked, else its threads'.
    private var botShown: ThreadSetup.Model {
        botPick ?? bot.map { ThreadSetup.Model(of: $0.bot.threadsAgent) } ?? ThreadSetup.Model(id: nil)
    }

    /// With a bot, the model it runs on: its threads' until one is picked, on the agent and login they start on (in
    /// Thread settings the threads' agent).
    private func botModelChip(_ bot: Bot, on box: BotStore) -> some View {
        let agent = bot.threadsAgent
        let shown = ThreadPick(login: agent.login, model: botShown)
        return Button { choosingModel = true } label: {
            ChipLabel {
                AgentIcon(registry: box.agentRegistry(agent.backend), size: 16)
                Text(box.chipName(shown))
            }
        }
        .buttonStyle(PressScale())
        .readsModelName(of: shown, from: box)
        .accessibilityLabel(L10n.tr("Model"))
        .codyncSheet(isPresented: $choosingModel) {
            ModelPanel(backend: agent.backend, loginProfile: agent.loginProfile, model: Binding(get: { botShown.id }, set: { botPick = ThreadSetup.Model(id: $0) }),
                       options: Binding(get: { botShown.options }, set: { botPick = ThreadSetup.Model(id: botShown.id, options: $0) }),
                       seats: box.readySeats(on: agent.login).filter { $0.login == agent.login }, pickSeat: { _ in })
                .environment(box)
        }
    }

    /// Who it's with: the bots (each with its computer once they're on several), then No bot where it can be.
    private var withMenu: some View {
        let many = Set(bots.map(\.ref.computerId)).count > 1
        return DropdownMenu {
            bots.map { item in
                MenuItem(many ? "\(item.bot.name) · \(store(item.ref.computerId)?.hostName ?? item.computer.name)" : item.bot.name,
                         selected: item.ref == with) { with = item.ref }
            } + (plain == nil ? [] : [MenuItem("No bot", icon: "app.dashed", selected: with == nil, divider: !bots.isEmpty) { with = nil }])
        } label: {
            ChipLabel {
                if let bot {
                    BotAvatar(bot: bot.bot, size: 18, animated: false)
                    Text(bot.bot.name).frame(maxWidth: botRoom)
                } else if with == nil {
                    NoBotAvatar(size: 18)
                    Text(L10n.tr("No bot"))
                } else {
                    Text(L10n.tr("Choose a bot"))
                }
            }
        }
        .accessibilityLabel(L10n.tr("Choose a bot"))
    }

    /// The agent and model a thread without a bot runs on; it opens the model panel.
    private func modelChip(_ plain: BotStore) -> some View {
        let shown = ThreadPick(login: login, model: ThreadSetup.Model(id: model, options: options))
        return Button { choosingModel = true } label: {
            ChipLabel {
                AgentIcon(registry: plain.agentRegistry(login.backend), size: 16)
                Text(plain.chipName(shown))
            }
        }
        .buttonStyle(PressScale())
        .readsModelName(of: shown, from: plain)
        .accessibilityLabel(L10n.tr("Model"))
        .codyncSheet(isPresented: $choosingModel) {
            ModelPanel(backend: login.backend, loginProfile: login.loginProfile, model: $model, options: $options,
                       mode: Binding(get: { approval?.mode ?? AgentMode.auto }, set: { approval = ThreadSetup.Approval(mode: $0) }),
                       seats: plain.readySeats(on: login), pickSeat: { seat in
                           if seat.backend != login.backend { approval = nil }
                           login = seat
                           model = nil
                           options = [:]
                       })
                .environment(plain)
        }
    }

    /// Starts the thread; true once the computer took it. Its chat then takes this page's place.
    private func send(_ text: String) async -> Bool {
        let start: (store: BotStore, botId: String?, setup: ThreadSetup?)
        if with == nil, let plain {
            start = (plain, nil, .plain(login, home: folder ?? defaultFolder(plain), model: model, options: options, approval: approval))
        } else if let bot, let botStore = store(bot.ref.computerId) {
            start = (botStore, bot.bot.id, .withBot(cwd: folder, model: botModel, remote: remote))
        } else {
            return false
        }
        error = nil
        let botId: String, taskId: String
        do {
            (botId, taskId) = try await start.store.startThread(botId: start.botId, text: text, setup: start.setup)
        } catch {
            self.error = error.localizedDescription
            return false
        }
        start.store.setComposerDraft("", for: Self.draftKey)
        let computer = start.store.computer.id
        let task = await start.store.threadStarted(botId: botId, taskId: taskId)
        guard !Task.isCancelled, let item = item(computer, botId) else { return true }
        if let task {
            started = ThreadTarget(of: item, task: task)
        } else {
            dismiss()
            if !item.bot.plain { openDetails(item) }
        }
        return true
    }
}
