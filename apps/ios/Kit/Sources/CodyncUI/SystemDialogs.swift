import CodyncKit
import SwiftUI

// MARK: - System dialogs

public extension View {
    /// A confirmation (delete, stop, sign out, a choice to make): the system action sheet, in the app's language,
    /// with its title, the actions (`destructive` in red) and Cancel. `onCancel` runs when it closes without an action.
    func confirmation(_ title: String, isPresented: Binding<Bool>, message: String? = nil, onCancel: (() -> Void)? = nil,
                      actions: @escaping () -> [DialogAction]) -> some View {
        confirmationDialog(Text(L10n.tr(title)), isPresented: isPresented, titleVisibility: .visible) {
            DialogActionButtons(actions: actions())
            Button(role: .cancel) { onCancel?() } label: { Text(L10n.tr("Cancel")) }
        } message: {
            if let message, !message.isEmpty { Text(L10n.tr(message)) }
        }
    }

    /// Something to read (an error, an explanation): the system alert with OK, in the app's language. With `actions`
    /// it offers them beside Cancel instead (a code to copy before its page opens).
    func notice(_ title: String, isPresented: Binding<Bool>, message: String? = nil,
                actions: @escaping () -> [DialogAction] = { [] }) -> some View {
        alert(Text(L10n.tr(title)), isPresented: isPresented) {
            let shown = actions()
            DialogActionButtons(actions: shown)
            Button(role: .cancel) {} label: { Text(L10n.tr(shown.isEmpty ? "OK" : "Cancel")) }
        } message: {
            if let message, !message.isEmpty { Text(L10n.tr(message)) }
        }
    }
}

/// A system dialog's own actions, each translated, `destructive` ones with the destructive role.
private struct DialogActionButtons: View {
    let actions: [DialogAction]

    var body: some View {
        ForEach(actions) { action in
            Button(role: action.destructive ? .destructive : nil, action: action.action) { Text(L10n.tr(action.title)) }
                .disabled(!action.enabled)
        }
    }
}
