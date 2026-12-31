import CodyncKit
import CodyncUI
import SwiftUI

/// The computer a page shows, as its badge: the menu of every computer, for a page about one of them. One that `waits`
/// for the user says so in the menu, and while one not shown does, the badge has the amber dot.
struct ComputerPicker: View {
    let shown: Computer
    var waits: (BotStore) -> Bool = { _ in false }
    let pick: (ComputerID) -> Void
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        let needsYou = L10n.tr(NotificationDot.needsYou.label)
        let other = accounts.computers.first { $0.id != shown.id && accounts.store(for: $0.id).map(waits) == true }
        DropdownMenu {
            accounts.computers.map { computer in
                let store = accounts.store(for: computer.id)
                let notes = [store.map(waits) == true ? needsYou : nil, store?.outOfReach.map { L10n.tr($0) }].compactMap(\.self)
                return MenuItem(computer.name, selected: computer.id == shown.id, verbatim: true,
                                detail: notes.isEmpty ? nil : notes.joined(separator: " · ")) { pick(computer.id) }
            }
        } label: {
            ComputerBadge(shown, size: 28)
                .overlay(alignment: .topTrailing) { if other != nil { NotificationDotView(.needsYou, size: 8) } }
        }
        .accessibilityLabel([L10n.fill(L10n.tr("Computer: {name}"), ["name": shown.name]), other.map { "\($0.name): \(needsYou)" }]
            .compactMap(\.self).joined(separator: ", "))
    }
}
