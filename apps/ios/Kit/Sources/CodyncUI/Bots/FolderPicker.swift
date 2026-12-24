import CodyncKit
import SwiftUI

/// Chooses a folder on the bot's computer, the system way: a sheet with its own navigation stack, the computer and its
/// recent workspaces first (searchable, the one picked checked), and Browse other folders pushing one page per folder.
/// Cancel and Use this folder sit in the navigation bar. With `remote` (a new thread's folder) the computer is a row
/// of computers: the bot's own first, then the other computers that let the bot work in their files; picking one
/// lists the folders it was granted there, each browsed inside on its own page (`RemoteFolderPage`).
struct FolderPicker: View {
    let start: String?
    var remote: RemotePicking?
    let onPick: (String) -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var stack: [FolderRoute] = []
    @State private var recents = WorkspacePickerState()
    @State private var confirm = WorkspaceConfirm()
    @State private var saveTask: Task<Void, Never>?
    @State private var selected = ""
    @State private var filter = ""
    /// Opens tall, so Browse other folders shows under a long history; it can be pulled down to half.
    @State private var detent = PresentationDetent.large
    /// The bot's other computers that let it work in their files (`remote`), once read.
    @State private var computers: [BotComputer] = []
    /// The other computer whose folders show; nil: the bot's own.
    @State private var on: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(start: String?, remote: RemotePicking? = nil, onPick: @escaping (String) -> Void) {
        self.start = start
        self.remote = remote
        self.onPick = onPick
        _on = State(initialValue: remote?.picked?.computer)
    }

    private var onComputer: BotComputer? { on.flatMap { name in computers.first { $0.computer == name } } }

    private var online: Bool { model.connection == .online }
    private var history: [RecentWorkspace] { recents.listing?.recent ?? [] }
    private var shown: [RecentWorkspace] { history.filter { filter.isEmpty || $0.path.localizedCaseInsensitiveContains(filter) } }

    var body: some View {
        NavigationStack(path: $stack) {
            recentPage
                .navigationDestination(for: FolderRoute.self) { route in
                    if case let .remote(computer, path) = route, let remote {
                        RemoteFolderPage(botId: remote.botId, computer: computer, path: path, online: online) { picked in
                            remote.pick(RemoteFolder(computer: computer, path: picked))
                        }
                    } else {
                        FolderPage(route: route, stack: $stack, online: online, confirm: confirm, use: use)
                    }
                }
        }
        .presentationDetents([.medium, .large], selection: $detent)
        // A page coming back into view keeps what it loaded.
        .task(id: model.connection) { await recents.refresh(nil, model: model) }
        .task(id: model.connection) { await readComputers() }
        .onChange(of: stack) { confirm.error = nil }
        .onDisappear { saveTask?.cancel() }
    }

    private var recentPage: some View {
        List {
            Section {
                if computers.isEmpty {
                    LabeledContent {
                        Text(L10n.tr(online ? "Connected" : "Not connected"))
                    } label: {
                        Label(model.hello?.name ?? L10n.tr("Computer"), systemImage: "desktopcomputer").lineLimit(1)
                    }
                } else {
                    computerRow(nil, name: model.hello?.name ?? L10n.tr("Computer"), symbol: "desktopcomputer")
                    ForEach(computers) { computerRow($0.computer, name: $0.computer, symbol: "network") }
                }
            } header: {
                Text(L10n.tr("Your bot will work in this folder.")).textCase(nil)
            }
            if let onComputer {
                remoteFolders(onComputer)
            } else {
                homeSections
            }
        }
        .disabled(confirm.saving)
        .searchField($filter, prompt: L10n.tr("Search recent workspaces"), shown: onComputer == nil && !history.isEmpty)
        .navigationTitle(L10n.tr("Choose workspace"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button { dismiss() } label: { Image(systemName: "xmark") }.accessibilityLabel(L10n.tr("Cancel"))
            }
            ToolbarItem(placement: .confirmationAction) {
                UseFolderButton(saving: confirm.saving, enabled: onComputer == nil && !selected.isEmpty && online && !recents.busy) {
                    use(selected, recents.listing)
                }
            }
        }
    }

    /// The bot's own computer (`computer` nil) or one of its other computers, checked while its folders show.
    private func computerRow(_ computer: String?, name: String, symbol: String) -> some View {
        Button {
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { on = computer }
        } label: {
            HStack(spacing: Space.s12) {
                Label(name, systemImage: symbol).lineLimit(1)
                Spacer(minLength: Space.s4)
                if on == computer { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint) }
            }
            .contentShape(Rectangle())
        }
        .foregroundStyle(.primary)
        .accessibilityAddTraits(on == computer ? .isSelected : [])
    }

    /// The folders the bot was granted on `computer`, each opening its page there.
    private func remoteFolders(_ computer: BotComputer) -> some View {
        Section {
            ForEach(computer.allowed?.folders ?? [], id: \.self) { path in
                NavigationLink(value: FolderRoute.remote(computer: computer.computer, path: path)) {
                    Label {
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(path.folderName).lineLimit(1)
                            Text(path).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                        }
                    } icon: { Image(systemName: "folder") }
                }
            }
            if computer.allowed?.folders.isEmpty ?? true { NoteRow("No folders on this computer yet.") }
        } header: {
            Text(L10n.fill(L10n.tr("Folders on {computer}"), ["computer": computer.computer])).textCase(nil)
        }
    }

    @ViewBuilder private var homeSections: some View {
        if recents.busy {
            Section { LoadingRow() }
        } else if !history.isEmpty {
            Section(L10n.tr("Recent workspaces")) {
                ForEach(shown) { row($0) }
                if shown.isEmpty { NoteRow("No matching folders.") }
            }
        }
        if let error = confirm.error ?? recents.error { Section { ErrorRow(error) } }
        // With no history this is the first thing under the computer.
        Section {
            NavigationLink(value: start.map(FolderRoute.folder) ?? .home) {
                Label(L10n.tr("Browse other folders"), systemImage: "folder")
            }
        }
    }

    /// The other computers whose folders a thread may work in; none on a host without them, or when they can't be read.
    /// A computer picked before that no longer lets the bot in falls back to the bot's own.
    private func readComputers() async {
        guard let remote, online else { return }
        let read = (try? await model.botComputers(remote.botId))?.withFiles ?? []
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            computers = read
            if let on, !read.contains(where: { $0.computer == on }) { self.on = nil }
        }
    }

    private func row(_ item: RecentWorkspace) -> some View {
        Button {
            selected = item.path
            confirm.error = nil
        } label: {
            HStack(spacing: Space.s12) {
                Label {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(item.path.folderName).lineLimit(1)
                        Text(item.path).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    }
                } icon: { Image(systemName: "folder") }
                Spacer(minLength: Space.s4)
                if selected == item.path { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint) }
            }
            .contentShape(Rectangle())
        }
        .foregroundStyle(.primary)
        .accessibilityAddTraits(selected == item.path ? .isSelected : [])
    }

    private func use(_ path: String, _ listing: DirListing?) {
        saveTask = Task {
            if let chosen = await confirm.confirm(path, listing: listing, select: model.selectWorkspace, fetch: model.listDirs) {
                onPick(chosen)
            }
        }
    }
}

/// A page of the folder browser: the computer's home, or a folder. On a Windows host the empty path is the drive list,
/// the parent a drive root reports.
enum FolderRoute: Hashable {
    case home
    case folder(String)
    /// A folder on another computer, browsed inside what it lets the bot see.
    case remote(computer: String, path: String)

    var path: String? {
        if case .folder(let path) = self { path } else { nil }
    }
}

/// A folder picker that also offers the bot's other computers (a new thread's): the bot, the remote folder picked
/// already, and what picking one does.
struct RemotePicking {
    let botId: String
    let picked: RemoteFolder?
    let pick: (RemoteFolder) -> Void
}

/// The navigation bar's answer, in prominent glass as the sheet's confirming action.
struct UseFolderButton: View {
    let saving: Bool
    let enabled: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            if saving { Spinner(color: Palette.onAccent) } else { Text(L10n.tr("Use this folder")) }
        }
        .buttonStyle(.glassProminent)
        .disabled(!enabled || saving)
    }
}

struct LoadingRow: View {
    var body: some View { Spinner().frame(maxWidth: .infinity) }
}

struct NoteRow: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View { Text(L10n.tr(text)).foregroundStyle(.secondary) }
}

struct ErrorRow: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View { Text(L10n.tr(text)).foregroundStyle(Palette.danger) }
}

extension View {
    /// The system search field, only while there is something to search.
    @ViewBuilder func searchField(_ text: Binding<String>, prompt: String, shown: Bool = true) -> some View {
        if shown {
            searchable(text: text, prompt: prompt).searchPresentationToolbarBehavior(.avoidHidingContent)
        } else {
            self
        }
    }
}
