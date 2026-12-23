import CodyncKit
import SwiftUI

/// The account's cloud assistant apps (ChatGPT, Claude, …), each with its name, address and domain, the same on every
/// computer, and how many letters wait for it on this computer. Renamed (a new address; what it may do doesn't change) or forgotten from its `⋯` menu: an account name,
/// not access, so a phone may change it too. The computer is the `BotStore` in the environment.
struct CloudAssistantsCard: View {
    let assistants: [NetworkView.CloudAssistant]
    @Environment(BotStore.self) private var store
    @State private var renaming: NetworkView.CloudAssistant?
    @State private var forgetting: NetworkView.CloudAssistant?
    @State private var newName = ""

    /// The longest name an address holds, as the cloud keeps it.
    private let nameLimit = 40

    var body: some View {
        CardSection("Cloud assistants", footer: "Assistant apps you connected to your Codync account, each with its own address on every computer.") {
            ForEach(assistants) { row($0) }
        }
        .textPrompt("Rename assistant", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }),
                      message: "Its new address is used on every computer. What it may do doesn't change.",
                      field: DialogField("Name", text: $newName)) {
            // Read as the dialog shows: closing clears `renaming`.
            let target = renaming
            return [DialogAction("Save") {
                let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
                if let target, !name.isEmpty { Task { await store.renameAssistant(target.clientId, name: name) } }
            }]
        }
        .confirmation(L10n.fill(L10n.tr("Forget {name}?"), ["name": forgetting?.label ?? ""]),
                      isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
                      message: "It leaves your account on every computer, and its address is never used again. If it calls Codync again, it comes back with a new address.") {
            let target = forgetting
            return [DialogAction("Forget", destructive: true) {
                if let target { Task { await store.forgetAssistant(target.clientId) } }
            }]
        }
        .onChange(of: newName) {
            if newName.count > nameLimit { newName = String(newName.prefix(nameLimit)) }
        }
    }

    /// Its address and domain, then how many letters wait for it here, while some do (never their text).
    private func detail(_ assistant: NetworkView.CloudAssistant) -> String {
        guard let unread = assistant.unread, unread > 0 else { return assistant.detail }
        return assistant.detail + " · " + L10n.fill(L10n.tr(unread == 1 ? "{count} letter waiting" : "{count} letters waiting"), ["count": "\(unread)"])
    }

    /// Its name, then its address and domain; `⋯` to rename or forget it.
    private func row(_ assistant: NetworkView.CloudAssistant) -> some View {
        HStack(spacing: Space.s12) {
            Image(systemName: "cloud").foregroundStyle(Palette.secondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(verbatim: assistant.label).foregroundStyle(Palette.text).lineLimit(1)
                // Wraps, so a long address or domain never hides the count at its end.
                Text(verbatim: detail(assistant)).font(.caption).foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: Space.s8)
            DropdownMenu {
                [
                    MenuItem("Rename…", icon: "pencil") {
                        newName = assistant.address
                        renaming = assistant
                    },
                    MenuItem("Forget", icon: "trash", destructive: true) { forgetting = assistant },
                ]
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 15, weight: .medium))
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(L10n.tr("More"))
            .accessibilityIdentifier("network.assistant.\(assistant.address)")
            // A 44 pt target in a row of the card's height, its glyph near the card's edge.
            .padding(.vertical, -Space.s6)
            .padding(.trailing, -Space.s12)
        }
    }
}
