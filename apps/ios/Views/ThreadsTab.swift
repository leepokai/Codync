import CodyncKit
import CodyncUI
import SwiftUI

/// The Threads tab: the thread opened last, or a new one. The other threads are in the drawer at its left
/// (`ThreadListView`), which the button at the top left opens, or a swipe to the right.
struct ThreadsTab: View {
    let roster: [RosterItem]
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(\.tabRowRoom) private var room
    @AppStorage("hiddenComputers") private var hiddenComputers = ""

    var body: some View {
        NavigationStack {
            page.toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    DrawerButton("Thread list", dot: accounts.otherThreads(in: roster)) { app.drawer.open() }
                }
            }
        }
        // Another thread starts without the pages opened from the one before.
        .id(accounts.shownThread)
    }

    @ViewBuilder private var page: some View {
        let bots = accounts.threadBots(in: roster)
        let plains = accounts.plainThreadStores(hidden: hiddenComputers)
        let starts = !bots.isEmpty || !plains.isEmpty
        switch accounts.threadsPage {
        case let .thread(target):
            if let store = accounts.store(for: target.of.ref.computerId) {
                ThreadChatView(target, tabs: ChatOnTabs(covered: Bindable(app).threadCovered, room: room),
                               openChat: { app.openChat(of: target.of, at: $0) },
                               startThread: starts ? { app.startThread(by: .bar) } : nil)
                    .safeAreaInset(edge: .top, spacing: 0) { AccessBanners() }
                    .environment(store)
            }
        case .new where starts:
            NewThreadView(bots: bots, plains: plains, room: room, typing: Bindable(app).typesThread)
                .safeAreaInset(edge: .top, spacing: 0) { AccessBanners() }
        case .new:
            waiting(for: accounts.awaitsBots)
        case .awaited:
            waiting(for: true).task(id: accounts.awaited) { await accounts.findThread() }
        }
    }

    /// A computer is still to send what the page shows; or none can start a thread.
    private func waiting(for sent: Bool) -> some View {
        Group {
            if sent {
                Spinner(size: 28).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                EmptyState(title: "No threads right now", systemImage: "checklist", message: "Tasks your bots work on show up here.")
            }
        }
        .background(Palette.background)
        .listTitle(L10n.tr("Threads"), over: .words(accounts.connectionSummary(hidden: hiddenComputers)))
        .overTabRow()
    }
}
