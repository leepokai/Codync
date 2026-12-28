import CodyncKit
import SwiftUI

/// A new name for something (an artifact, a thread): `name` to start from, `prompt` in the empty field, and `save`
/// with the trimmed text once it changed; the sheet closes when it takes, and shows why when it doesn't.
struct RenameSheet: View {
    let title: String
    let prompt: String
    let name: String
    /// The field's accessibility identifier, for UI tests.
    var fieldID: String?
    let save: (String) async throws -> Void
    @Environment(\.dismissModal) private var dismiss
    @State private var text: String
    @State private var saving = false
    @State private var error: String?
    @FocusState private var focused: Bool

    init(_ title: String, prompt: String, name: String, fieldID: String? = nil, save: @escaping (String) async throws -> Void) {
        self.title = title
        self.prompt = prompt
        self.name = name
        self.fieldID = fieldID
        self.save = save
        _text = State(initialValue: name)
    }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title) {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark", action: submit)
                        .disabled(trimmed.isEmpty || trimmed == name)
                }
            }
            CardForm {
                CardSection {
                    TextField(L10n.tr(prompt), text: $text)
                        .focused($focused)
                        .submitLabel(.done)
                        .onSubmit(submit)
                        .accessibilityIdentifier(fieldID ?? "")
                }
                if let error {
                    Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled)
                }
            }
            .textFieldStyle(.plain)
        }
        .background(Palette.background)
        .presentationDetents([.medium])
        .onAppear { focused = true }
    }

    private func submit() {
        guard !saving, !trimmed.isEmpty, trimmed != name else { return }
        saving = true
        Task {
            do {
                try await save(trimmed)
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
            saving = false
        }
    }
}
