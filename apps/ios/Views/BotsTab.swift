import CodyncKit
import CodyncUI
import SwiftUI

/// The Bots tab: the chat of the bot opened last. The other bots are in the drawer at its left (`BotListView`), which the
/// button at the top left opens, or a swipe to the right.
struct BotsTab: View {
    /// The highest dot of the bots the page doesn't show.
    let others: NotificationDot?
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(\.tabRowRoom) private var room

    var body: some View {
        NavigationStack {
            page.opens(app.drawer, "Bot list", dot: others)
        }
        // Another chat starts without the pages opened from the one before.
        .id(accounts.selection)
    }

    @ViewBuilder private var page: some View {
        if let shown = accounts.selection, !accounts.selectionIsGone, let store = accounts.store(for: shown.computerId) {
            ChatView(botId: shown.botId, tabs: ChatOnTabs(covered: Bindable(app).chatCovered, returns: app.chatReturns, room: room))
                .safeAreaInset(edge: .top, spacing: 0) { AccessBanners() }
                .environment(store)
        } else {
            NoChatPage()
        }
    }
}

extension View {
    /// A tab's first page: its bar has the button that opens the list at its left, unless that stands there already.
    func opens(_ drawer: Drawer, _ title: String, dot: NotificationDot?) -> some View {
        toolbar {
            if !drawer.stands {
                ToolbarItem(placement: .topBarLeading) { DrawerButton(title, dot: dot) { drawer.open() } }
            }
        }
    }
}

/// The Bots tab before there is a bot: what its computers wait for, or how to make the first one.
private struct NoChatPage: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        let outdated = accounts.computers.compactMap { accounts.store(for: $0.id) }.filter { $0.mismatch != nil }
        ScrollView {
            VStack(spacing: 0) {
                if outdated.isEmpty { EmptyRoster() } else { ForEach(outdated, id: \.computer.id) { UpdateNotice(store: $0) } }
            }
            .padding(.horizontal, Space.s16)
        }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .background(Palette.background)
        .listTitle(L10n.tr("Bots"), over: .words(accounts.connectionSummary(hidden: "")))
        .overTabRow()
        .tracked(.screenViewed(.bots))
        .onAppear { app.chatCovered = false }
    }
}

/// The card of a computer that needs an update, or runs a newer version than this app.
struct UpdateNotice: View {
    let store: BotStore

    var body: some View {
        if let mismatch = store.mismatch {
            UpdateNeededCard(store: store, mismatch: mismatch).padding(.vertical, Space.s8).transition(.opacity)
        }
    }
}
