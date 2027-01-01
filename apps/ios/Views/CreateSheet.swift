import CodyncKit
import CodyncUI
import SwiftUI

/// The sheet that makes a bot, on the computer it has so far, or a group chat, whose bots decide that.
struct NewTarget: Identifiable {
    enum Kind { case bot(on: ComputerID), group }
    let id = UUID()
    let kind: Kind
}

private extension AccountStore {
    /// Every computer's store, in the list's order.
    var storesInOrder: [BotStore] { computers.compactMap { store(for: $0.id) } }
}

extension AppStore {
    /// Computers that can take a new bot once they're connected (not ones waiting for an update, or
    /// ones that won't come back: they turned this iPhone away, or are this computer's older identity).
    var botComputers: [BotStore] { accounts.storesInOrder.filter { $0.mismatch == nil && !accounts.isStale($0.computer.id) } }

    /// Computers that can take a new bot right now.
    var onlineBotComputers: [BotStore] { botComputers.filter { $0.connection == .online } }

    /// A new bot starts on the first computer online; the dialog's Computer row can move it.
    func newBot() {
        guard let store = onlineBotComputers.first ?? botComputers.first else { return }
        creating = NewTarget(kind: .bot(on: store.computer.id))
    }

    /// A group chat is made on a computer that one of its bots is on, whichever computers are in sight.
    func newGroup() {
        if !onlineBotComputers.isEmpty { creating = NewTarget(kind: .group) }
    }
}

extension View {
    /// Presents what `AppStore.creating` makes. It selects itself once made, as does a bot or group a chat opens.
    func createsBots() -> some View { modifier(CreateSheet()) }
}

private struct CreateSheet: ViewModifier {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts

    func body(content: Content) -> some View {
        @Bindable var app = app
        content
            .codyncSheet(item: $app.creating) { target in
                switch target.kind {
                case let .bot(computer):
                    if let store = accounts.store(for: computer) {
                        // A new bot can move to another computer until it's created: a new target
                        // (same sheet) keeps the sheet on that computer while it slides away.
                        NewBotView(computers: app.botComputers.map {
                                       ($0.computer.id, $0.connection == .online ? $0.hostName : "\($0.hostName) (offline)")
                                   },
                                   computer: Binding(get: { computer }, set: { app.creating = NewTarget(kind: .bot(on: $0)) }))
                            .environment(store)
                    }
                case .group:
                    NewGroupView(stores: app.botComputers)
                }
            }
            // Watched here, not in the sheet: the dialog closes as it selects, and a closing sheet sees no change.
            .onChange(of: accounts.storesInOrder.map(\.selection)) {
                for store in accounts.storesInOrder {
                    guard let botId = store.selection else { continue }
                    store.selection = nil
                    app.show(BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: botId))
                }
            }
    }
}
