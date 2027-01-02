import CodyncKit
import CodyncUI
import SwiftUI

/// The Bots tab: the chat of the bot opened last. The other bots are in the drawer at its left (`BotListView`), which the
/// button at the top left opens, or a swipe to the right.
struct BotsTab: View {
    /// The highest dot of the bots the page doesn't show.
    let others: NotificationDot?
    /// The computers the bot list shows.
    let shown: Set<ComputerID>
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        NavigationStack {
            page.opens(app.drawer, "Bot list", dot: others)
        }
        // Another chat starts without the pages opened from the one before, and so does what stands in for a removed one.
        .id(accounts.selectionIsRemoved ? nil : accounts.selection)
    }

    @ViewBuilder private var page: some View {
        if accounts.selectionIsRemoved {
            RemovedComputerPage()
        } else if let chat = accounts.selection, !accounts.selectionIsGone, let store = accounts.store(for: chat.computerId) {
            ChatView(botId: chat.botId, tabs: ChatOnTabs(covered: Bindable(app).chatCovered, readsBack: Bindable(app).chatReadsBack, keyboardIsUp: app.keyboardIsUp,
                                                         returns: app.toStart[.bots, default: 0]))
                .safeAreaBar(edge: .top, spacing: 0) {
                    if !app.drawer.stands { NoticesOverChat(outdated: accounts.outdated(of: shown, beside: chat.computerId)) }
                }
                .environment(store)
        } else {
            NoChatPage(shown: shown)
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

/// What the bot list begins with, on the page the app opens on too: a newer app, and the computers that wait for an update.
private struct UpdateNotices: View {
    let outdated: [BotStore]

    var body: some View {
        VStack(spacing: 0) {
            AppUpdateReminder()
            ForEach(outdated, id: \.computer.id) { UpdateNotice(store: $0) }
        }
        .padding(.horizontal, Space.s16)
    }
}

/// `UpdateNotices` under a chat's bar. The chat keeps most of the page: more of them scroll, and they give way to a keyboard.
private struct NoticesOverChat: View {
    let outdated: [BotStore]
    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 0) {
            if !app.keyboardIsUp {
                CappedHeight(max: 320) {
                    ViewThatFits(in: .vertical) {
                        UpdateNotices(outdated: outdated)
                        ScrollView { UpdateNotices(outdated: outdated) }
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: app.keyboardIsUp)
    }
}

/// In place of a chat whose computer was removed, until another one is chosen from the list.
private struct RemovedComputerPage: View {
    @Environment(AppStore.self) private var app

    var body: some View {
        EmptyState(title: "This computer was removed", systemImage: "desktopcomputer.trianglebadge.exclamationmark")
            .background(Palette.background)
            .overTabRow()
            .onAppear { app.chatCovered = false }
    }
}

/// The Bots tab before there is a bot: what its computers wait for, or how to make the first one. A list that stands beside
/// it says so itself.
private struct NoChatPage: View {
    let shown: Set<ComputerID>
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        let outdated = accounts.outdated(of: shown)
        ScrollView {
            if !app.drawer.stands {
                VStack(spacing: 0) {
                    UpdateNotices(outdated: outdated)
                    if outdated.isEmpty { EmptyRoster(shown: shown).padding(.horizontal, Space.s16) }
                }
            }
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
