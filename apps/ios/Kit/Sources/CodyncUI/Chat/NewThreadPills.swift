import CodyncKit
import SwiftUI

/// Who a new thread is with: the `bots` it can be with now, under their computer's name once they are on several, then **No bot**
/// where a computer can start one so. Another one starts from its own folder, place and model.
struct NewThreadWho: View {
    /// The one it is with; nil for no bot, or for one that went away with its computer.
    let bot: Bot?
    let bots: [RosterItem]
    let plains: [BotStore]
    let choice: NewThreadChoice
    let choose: (NewThreadChoice) -> Void
    @Environment(\.colorScheme) private var scheme
    @Environment(\.displayScale) private var scale
    /// The most room a bot's name gets, so the choices beside it stay in sight.
    @ScaledMetric(relativeTo: .subheadline) private var nameRoom: CGFloat = 120

    var body: some View {
        DropdownMenu { rows } label: {
            BoxPillLabel {
                if let bot {
                    BotAvatar(bot: bot, size: 18, animated: false)
                    Text(bot.name).frame(maxWidth: nameRoom)
                } else if choice.botId == nil {
                    NoBotAvatar(size: 16)
                    Text(L10n.tr("No bot"))
                } else {
                    Text(L10n.tr("Choose a bot"))
                }
            }
        }
        .glass(in: Capsule())
        .accessibilityLabel(L10n.tr("Choose a bot"))
        .accessibilityValue(bot?.name ?? (choice.botId == nil ? L10n.tr("No bot") : ""))
        .accessibilityIdentifier("thread-who")
    }

    private var rows: [MenuItem] {
        let computers = bots.reduce(into: [Computer]()) { all, item in if !all.contains(where: { $0.id == item.computer.id }) { all.append(item.computer) } }
        let rows = computers.enumerated().flatMap { at, computer in
            let own = bots.filter { $0.ref.computerId == computer.id }.map(row)
            guard computers.count > 1 else { return own }
            return [MenuItem(computer.name, icon: ComputerBadge.symbol(computer.device), divider: at > 0, verbatim: true, enabled: false) {}] + own
        }
        guard let plain = plains.first(where: { $0.computer.id == choice.computerId }) ?? plains.first else { return rows }
        return rows + [MenuItem("No bot", icon: "app.dashed", selected: choice.botId == nil, divider: !rows.isEmpty) {
            if choice.botId != nil { choose(NewThreadChoice(computerId: plain.computer.id)) }
        }]
    }

    private func row(_ item: RosterItem) -> MenuItem {
        let chosen = choice.isWith(item.ref)
        return MenuItem(item.bot.name, image: MenuImage.face(of: item.bot, in: scheme, scale: scale), selected: chosen, verbatim: true) {
            if !chosen { choose(NewThreadChoice(computerId: item.ref.computerId, botId: item.ref.botId)) }
        }
    }
}

/// Where a new thread works, on `box`'s computer: without a bot that computer first, where several can start one; the folder (the
/// bot's projects and its own, or one of the thread's own), any other through the picker; and in a git project of the bot whether
/// it gets a worktree.
struct NewThreadWhere: View {
    let plains: [BotStore]
    /// Nil: no bot.
    let bot: Bot?
    let box: BotStore
    let choice: NewThreadChoice
    let choose: (NewThreadChoice) -> Void
    @State private var browsing = false
    /// The most room a folder's name gets; the app's own ("Own folder") shows whole.
    @ScaledMetric(relativeTo: .subheadline) private var folderRoom: CGFloat = 120

    var body: some View {
        let title = title
        DropdownMenu { computers + folders + places } label: {
            BoxPillLabel {
                Image(systemName: choice.remote == nil ? "folder" : "network").foregroundStyle(Palette.secondary)
                Text(verbatim: title).frame(maxWidth: title == L10n.tr("Own folder") ? nil : folderRoom)
                if inWorktree { Image(systemName: "arrow.triangle.branch").font(.caption).foregroundStyle(Palette.secondary) }
            }
        }
        .glass(in: Capsule())
        .accessibilityLabel(L10n.tr("Workspace"))
        .accessibilityValue([box.hostName, title, inWorktree ? L10n.tr("New worktree") : nil].compactMap(\.self).joined(separator: ", "))
        .accessibilityIdentifier("thread-folder")
        .codyncSheet(isPresented: $browsing, stack: .own) {
            FolderPicker(start: picked ?? box.hello?.home, remote: remotePicking) { path in
                work(in: path)
                browsing = false
            }
            .environment(box)
        }
        .holdsBox(browsing)
    }

    private var fallback: String? { bot?.threadFolder ?? box.plainThreadFolder }
    private var picked: String? { choice.cwd ?? fallback }

    private var title: String { choice.remote.map { "\($0.computer):\($0.path.folderName)" } ?? name(of: picked) }

    private func name(of path: String?) -> String {
        guard let path, !(path == bot?.cwd && bot?.managedWorkspace == true) else { return L10n.tr("Own folder") }
        return path.folderName
    }

    private func change(_ part: (inout NewThreadChoice) -> Void) {
        var next = choice
        part(&next)
        choose(next)
    }

    private func work(in path: String?) {
        change {
            $0.cwd = path == fallback ? nil : path
            $0.remote = nil
        }
    }

    /// Without a bot: the computers that can start one so, while there is another than `box` (which may have gone away).
    private var computers: [MenuItem] {
        guard bot == nil, plains.contains(where: { $0 !== box }) else { return [] }
        return plains.map { store in
            MenuItem(store.hostName, icon: ComputerBadge.symbol(store.computer.device), selected: store === box, verbatim: true) {
                if store !== box { choose(NewThreadChoice(computerId: store.computer.id)) }
            }
        }
    }

    private var folders: [MenuItem] {
        let projects = bot?.projects ?? []
        let own: [String?] = bot.map { projects.contains($0.cwd) ? projects : projects + [$0.cwd] } ?? [fallback]
        let elsewhere = choice.remote != nil || !own.contains(picked)
        var rows = own.map { path in
            MenuItem(name(of: path), icon: "folder", selected: !elsewhere && path == picked, verbatim: true) { work(in: path) }
        }
        rows[0].divider = !computers.isEmpty
        if elsewhere { rows.append(MenuItem(title, icon: choice.remote == nil ? "folder" : "network", selected: true, verbatim: true) {}) }
        return rows + [MenuItem("Browse other folders", icon: "folder.badge.plus") { browsing = true }]
    }

    /// With a bot, the picker also offers its other computers: a folder there is worked in from here.
    private var remotePicking: RemotePicking? {
        bot.map { bot in
            RemotePicking(botId: bot.id, picked: choice.remote) { folder in
                change {
                    $0.remote = folder
                    $0.cwd = nil
                }
                browsing = false
            }
        }
    }

    private var offersPlace: Bool { box.placesThreads && bot?.offersPlace(for: choice) == true }
    private var inWorktree: Bool { offersPlace && bot?.place(for: choice) == .worktree }

    /// Side by side is there only as the bot's own way, for the user to come back to.
    private var places: [MenuItem] {
        guard offersPlace, let bot else { return [] }
        let shown = bot.place(for: choice)
        let pick = { (place: ThreadPlace?) in
            change {
                // The bot's own way stays the bot's to say.
                $0.place = nil
                if bot.place(for: $0) != place { $0.place = place }
            }
        }
        var rows = [
            MenuItem("Here", icon: "folder", selected: shown == .here) { pick(.here) },
            MenuItem("New worktree", icon: "arrow.triangle.branch", selected: shown == .worktree) { pick(.worktree) },
        ]
        if choice.remote == nil, bot.worktreeMode == .sideBySide {
            // Shorter than the setting's own line, which the menu cuts after three.
            rows.insert(MenuItem(WorktreeMode.sideBySide.title, icon: "square.split.2x1", selected: shown == nil,
                                 detail: L10n.tr("Its own worktree when another thread works here")) { pick(nil) }, at: 0)
        }
        rows[0].divider = true
        return rows
    }
}

/// What a new thread runs on, in its box's row as a chat's (`ModelChip`): its agent's logo and the model, which open the model panel.
struct NewThreadModel<Panel: View>: View {
    let box: BotStore
    let shown: ThreadPick
    @ViewBuilder let panel: () -> Panel
    @State private var choosing = false

    var body: some View {
        Button { choosing = true } label: {
            RunChipLabel(registry: box.agentRegistry(shown.login.backend), account: box.accountName(shown.login), model: box.chipName(shown), run: nil)
        }
        .buttonStyle(PressScale())
        .readsModelName(of: shown, from: box)
        .accessibilityLabel(L10n.tr("Model"))
        .accessibilityValue(box.chipName(shown))
        .codyncSheet(isPresented: $choosing) { panel().environment(box) }
        .opensForBox($choosing)
    }
}
