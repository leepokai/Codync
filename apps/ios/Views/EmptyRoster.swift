import CodyncKit
import CodyncUI
import SwiftUI

/// What stands where the bots would, before there is one: how to make the first, or how to reach a computer that can. While a
/// computer is still sending its bots, nobody knows that there is none.
struct EmptyRoster: View {
    /// The computers the list shows: only theirs are waited for.
    let shown: Set<ComputerID>
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        if accounts.awaitsBots(of: shown) { Spinner(size: 28).frame(maxWidth: .infinity).padding(.vertical, Space.s40) } else { invitation }
    }

    private var invitation: some View {
        // Computers that turned this iPhone away count as none: the way on is in Computers.
        let hasComputer = accounts.computers.contains { !accounts.isStale($0.id) }
        return VStack(spacing: Space.s14) {
            CharacterAvatar(shape: "cloud", color: "green", size: 72)
            Text(L10n.tr("No bots yet")).font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
            Text(L10n.tr(hasComputer
                 ? "Create a bot for each kind of work — a reviewer, a fixer, a docs writer — and point it at a project."
                 : "Ask one of your account's computers for access, or pair one with its code."))
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            if !app.botComputers.isEmpty {
                Button(L10n.tr("Create your first bot"), action: app.newBot)
                    .buttonStyle(.primary)
            } else if !hasComputer {
                Button(L10n.tr("Computers")) { app.showComputers = true }
                    .buttonStyle(.primary)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.s40)
        .onChange(of: shown, initial: true) { for id in shown { accounts.store(for: id)?.listedEmpty() } }
    }
}
