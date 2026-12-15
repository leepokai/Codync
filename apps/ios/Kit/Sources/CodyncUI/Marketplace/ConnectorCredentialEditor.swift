import CodyncKit
import SwiftUI

/// New values for a connector's saved keys (Credentials, and Reconnect on an installed connector whose key was
/// refused). They go to the host over the setup API, which clears the refusal and checks the connector again.
struct ConnectorCredentialEditor: View {
    let connector: InstalledConnector
    /// After the host took the new values.
    var saved: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var fields: [String: String] = [:]
    @State private var saving = false
    @State private var error: String?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(connector.name) {
                if saving { Spinner() }
                else { IconButton("Save credentials", systemImage: "checkmark") { save() }.disabled(fields.values.allSatisfy(\.isEmpty)) }
            }
            CardForm {
                CardSection(footer: "Enter only the values you want to replace. You can use an op:// reference.") {
                    ForEach(connector.keys, id: \.self) { key in
                        SecureField(key, text: Binding(get: { fields[key] ?? "" }, set: { fields[key] = $0 })).plainTextInput()
                    }
                }
                if let error { Text(L10n.tr(error)).foregroundStyle(Palette.danger) }
            }
        }
        .background(Palette.background)
        .textFieldStyle(.plain)
        .onDisappear { fields.removeAll() }
    }

    private func save() {
        guard let client = model.client else { return }
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                try await client.updateConnectorCredentials(connector.id, fields: fields.filter { !$0.value.isEmpty })
                fields.removeAll()
                saved()
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}
