import CodyncKit
import CodyncUI
import SwiftUI

/// The computer a page shows, as its badge: the menu of every computer, for a page about one of them.
struct ComputerPicker: View {
    let shown: Computer
    let pick: (ComputerID) -> Void
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        DropdownMenu {
            accounts.computers.map { computer in
                let store = accounts.store(for: computer.id)
                return MenuItem(computer.name, selected: computer.id == shown.id, verbatim: true,
                                detail: store?.connection == .online ? nil : store.map { L10n.tr($0.statusText) }) { pick(computer.id) }
            }
        } label: {
            ComputerBadge(shown, size: 28)
        }
        .accessibilityLabel(L10n.fill(L10n.tr("Computer: {name}"), ["name": shown.name]))
    }
}
