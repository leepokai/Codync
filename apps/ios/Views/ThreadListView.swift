import CodyncKit
import CodyncUI
import SwiftUI

/// The thread list, in the drawer on the Threads tab: every task of the bots on the computers the bot list shows, in its
/// order, laid out as its filter menu says. Its bar, the bot list's: the account, the title over how the computers are
/// connected, then the filter menu, Search (threads by title or bot, flat and newest first) and New thread.
struct ThreadListView: View {
    let roster: [RosterItem]
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @AppStorage(ListLayout.threadsGroup) private var grouping = ThreadGrouping.folder.rawValue
    @AppStorage(ListLayout.threadsByActivity) private var byActivity = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The rows while the drawer is open: nothing moves under the finger.
    @State private var held = HeldRows<ThreadSections<RosterItem>, [AnyHashable]>()
    /// What the search finds threads by; nil while it is closed.
    @State private var query: String?

    /// How many seconds nobody touches the open list before it catches up with what came and moved meanwhile.
    private static let rest: TimeInterval = 10

    var body: some View {
        let sections = held.inPlace(sections, as: arrangement)
        let found = found
        Group {
            if found?.isEmpty == true {
                EmptyState(title: "No results", systemImage: "magnifyingglass")
            } else if found == nil, sections.items.isEmpty {
                NoThreads(awaited: accounts.awaitsBots)
            } else {
                ThreadList(sections: sections, found: found, shown: accounts.shownThread,
                           store: { accounts.store(for: $0.ref.computerId) }, open: { app.choose($0) },
                           openDetails: { app.openDetails(of: $0, on: $1) }, openChat: { app.openChat(of: $0, at: $1) },
                           loadMore: { shownStores.forEach { $0.loadOlderThreads() } })
            }
        }
        .background(Palette.background)
        .safeAreaBar(edge: .top, spacing: 0) { header }
        .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
        .onChange(of: app.drawer.shows(.threads), initial: true) { _, shown in
            if shown {
                hold()
            } else {
                held.release()
                query = nil
            }
        }
        .onChange(of: arrangement) { hold() }
        .onChange(of: query == nil) { _, closed in app.drawer.fillsScreen = !closed }
        .task(id: app.drawer.shows(.threads)) {
            while app.drawer.shows(.threads), await Touches.rested(for: Self.rest) {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { hold() }
            }
        }
        // Older threads, first page of each computer that lists them, again whenever a computer starts them over.
        .task(id: shownStores.map { "\($0.computer.id)/\($0.olderThreadsGeneration)/\($0.listsOlderThreads)" }) {
            shownStores.forEach { $0.loadFirstOlderThreads() }
        }
    }

    private var header: some View {
        DrawerHeader("Threads", line: accounts.connectionSummary(hidden: hiddenComputers), search: $query, prompt: "Search") {
            AccountSwitcherButton()
        } buttons: {
            ComputerFilterHeader(accounts: accounts, hidden: $hiddenComputers, manage: { app.showComputers = true }) {
                group(.folder, "Group by folder", .folder)
                group(.bot, "Group by bot", .bot)
                group(.computer, "Group by computer", .computer)
                group(.status, "Group by status", .status)
                Divider()
                ListLayout.option("Sort by last active", ListLayout.tracked($byActivity, .threads, .activity, reduceMotion: reduceMotion))
                if !statusKeepers.isEmpty {
                    Divider()
                    ListLayout.option("Show bot threads' status",
                                      detail: "Working, needs-you and failed marks on threads your bots started", botStatus)
                }
            }
            Button(L10n.tr("Search"), systemImage: "magnifyingglass") { query = "" }
            Button(L10n.tr("New thread"), systemImage: "plus") { app.startThread(by: .drawer) }
                .disabled(accounts.threadBots(in: roster).isEmpty && accounts.plainThreadStores(hidden: hiddenComputers).isEmpty)
        }
    }

    private var sections: ThreadSections<RosterItem> {
        ThreadSections(roster, grouping: ThreadGrouping(rawValue: grouping) ?? .folder, byActivity: byActivity, key: key,
                       computer: { $0.computer.name }, bot: \.bot, botStatus: showsStatus)
    }

    private var found: [ThreadSections<RosterItem>.Item]? {
        let words = (query ?? "").trimmingCharacters(in: .whitespaces)
        return words.isEmpty ? nil : ThreadSections.found(roster, matching: words, key: key, bot: \.bot, botStatus: showsStatus)
    }

    private func key(_ item: RosterItem) -> String { "\(item.ref.computerId)/\(item.ref.botId)" }

    private func showsStatus(_ item: RosterItem) -> Bool { accounts.store(for: item.ref.computerId)?.showsBotThreadStatus ?? false }

    private func hold() { if app.drawer.shows(.threads) { held.hold(sections, as: arrangement) } }

    /// How the user has the list laid out.
    private var arrangement: [AnyHashable] { [grouping, byActivity, hiddenComputers, shownStores.map(\.showsBotThreadStatus)] }

    /// The shown computers that keep *Show bot threads' status* (hosts before it don't): the computer keeps it, so it
    /// reaches every device of the account.
    private var statusKeepers: [BotStore] {
        shownStores.filter { $0.connection == .online && $0.hello?.botThreadStatus != nil }
    }

    private var botStatus: Binding<Bool> {
        Binding(get: { statusKeepers.allSatisfy(\.showsBotThreadStatus) }, set: { on in
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { for store in statusKeepers { store.setBotThreadStatus(on) } }
        })
    }

    private var shownStores: [BotStore] { accounts.shownStores(hidden: hiddenComputers) }

    /// One grouping of the list's four, one at a time: unchecking it groups nothing.
    private func group(_ by: ThreadGrouping, _ title: String, _ option: AnalyticsEvent.ListOption) -> some View {
        ListLayout.option(title, Binding(get: { grouping == by.rawValue }, set: { on in
            Analytics.shared.capture(.listLayoutChanged(.threads, option: option, on: on))
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { grouping = (on ? by : .none).rawValue }
        }))
    }
}

/// In the place of threads, in the list and on the tab's page: a computer is still to send them (`awaited`), or there are none.
struct NoThreads: View {
    let awaited: Bool

    var body: some View {
        if awaited {
            Spinner(size: 28).frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            EmptyState(title: "No threads right now", systemImage: "checklist", message: "Tasks your bots work on show up here.")
        }
    }
}
