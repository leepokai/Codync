import CodyncKit
import SwiftUI

/// A thread's new name; the computer trims it to one line and every app shows it.
struct ThreadRenameSheet: View {
    let botId: String
    let task: WorkTask
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var title: String
    @State private var saving = false
    @State private var error: String?
    @FocusState private var focused: Bool

    init(botId: String, task: WorkTask) {
        self.botId = botId
        self.task = task
        _title = State(initialValue: task.title)
    }

    private var trimmed: String { title.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Rename thread") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark", action: save)
                        .disabled(trimmed.isEmpty || trimmed == task.title)
                }
            }
            CardForm {
                CardSection {
                    TextField(L10n.tr("Thread name"), text: $title)
                        .focused($focused)
                        .submitLabel(.done)
                        .onSubmit(save)
                        .accessibilityIdentifier("thread-rename-field")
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

    private func save() {
        guard !saving, !trimmed.isEmpty, trimmed != task.title else { return }
        saving = true
        Task {
            do {
                try await model.renameWork(botId: botId, taskId: task.id, title: trimmed)
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
            saving = false
        }
    }
}
