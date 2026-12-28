import CodyncKit
import SwiftUI

/// The row at a chat's top while its computer may have earlier messages; coming into sight asks for them. The reader
/// scrolls up to it, except in a chat shorter than the screen: there it is in sight from the start and takes no room,
/// so nothing moves when it leaves.
struct EarlierRow: View {
    @State private var takesRoom: Bool

    init(scrolledTo: Bool) { _takesRoom = State(initialValue: scrolledTo) }

    var body: some View {
        Spinner(size: 14)
            .frame(maxWidth: .infinity)
            .padding(.vertical, Space.s14)
            .accessibilityLabel(L10n.tr("Loading earlier messages"))
            .opacity(takesRoom ? 1 : 0)
            .frame(height: takesRoom ? nil : 0)
            // A long chat makes it too as it opens, before it goes to its end: from there the reader scrolls to it.
            .onDisappear { takesRoom = true }
    }
}
