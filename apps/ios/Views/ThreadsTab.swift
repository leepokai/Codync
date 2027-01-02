import CodyncKit
import CodyncUI
import SwiftUI

/// The Threads tab: the thread opened last, or a new one. The other threads are in the drawer at its left
/// (`ThreadListView`), which the button at the top left opens, or a swipe to the right.
struct ThreadsTab: View {
    let roster: [RosterItem]
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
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
        switch accounts.threadsPage {
        case let .thread(target):
            if let store = accounts.store(for: target.of.ref.computerId) {
                ThreadChatView(target, tabs: ChatOnTabs(covered: Bindable(app).threadCovered, readsBack: Bindable(app).threadReadsBack,
                                                        keyboardIsUp: app.keyboardIsUp),
                               openChat: { app.openChat(of: target.of, at: $0) })
                    .environment(store)
            }
        case .new:
            let bots = accounts.threadBots(in: roster)
            let plains = accounts.plainThreadStores(hidden: hiddenComputers)
            if bots.isEmpty, plains.isEmpty {
                waiting(for: accounts.awaitsBots)
            } else {
                NewThreadView(bots: bots, plains: plains, typing: Bindable(app).typesThread)
                    // A thread that went away under a page opened from it takes that page along.
                    .onAppear { app.threadCovered = false }
            }
        case .awaited:
            waiting(for: true).task(id: accounts.awaited) { await accounts.findThread() }
        }
    }

    /// A computer is still to send what the page shows; or none can start a thread.
    private func waiting(for awaited: Bool) -> some View {
        NoThreads(awaited: awaited)
            .background(Palette.background)
            .listTitle(L10n.tr("Threads"), over: .words(accounts.connectionSummary(hidden: hiddenComputers)))
            .overTabRow()
            .onAppear { app.threadCovered = false }
    }
}
