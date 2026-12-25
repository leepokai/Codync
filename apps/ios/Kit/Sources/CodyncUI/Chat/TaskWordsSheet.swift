import CodyncKit
import SwiftUI

/// A task's details (the desktop's `TaskWordsSheet`): what it was handed out with, and what was said about it since,
/// each with who and when. From a thread's title, and from the row of a task that waits.
struct TaskWordsSheet: View {
    let botId: String
    /// The task as it was opened from; the bot's own copy is read while it carries one.
    let task: WorkTask
    @Environment(BotStore.self) private var model
    @State private var words: TaskWords?
    @State private var error: String?
    /// Bumped by Try again, to read them once more.
    @State private var attempt = 0
    /// Counted once, as it opens; read again as more is said meanwhile.
    @State private var counted = false

    var body: some View {
        let bot = model.bots[botId]
        let task = bot?.work.first { $0.id == self.task.id } ?? self.task
        VStack(spacing: 0) {
            ModalHeader { Text(verbatim: task.title) } trailing: { EmptyView() }
            CardForm {
                if let words {
                    CardSection("Brief") { SaidWords(said: words.brief, bot: bot?.name ?? "") }
                        .accessibilityIdentifier("task-brief")
                    if !words.later.isEmpty {
                        CardSection("Added later") {
                            ForEach(Array(words.later.enumerated()), id: \.offset) { _, said in SaidWords(said: said, bot: bot?.name ?? "") }
                        }
                        .accessibilityIdentifier("task-later")
                    }
                } else if let error {
                    VStack(spacing: Space.s8) {
                        Text(L10n.tr(error))
                            .font(.footnote)
                            .foregroundStyle(Palette.danger)
                            .multilineTextAlignment(.center)
                            .textSelection(.enabled)
                        Button(L10n.tr("Try again")) {
                            self.error = nil
                            attempt += 1
                        }
                        .buttonStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity)
                } else {
                    Spinner(size: 14).accessibilityLabel(L10n.tr("Loading")).frame(maxWidth: .infinity)
                }
            }
        }
        .background(Palette.background)
        .presentationDetents([.medium, .large])
        .task(id: [task.later, attempt]) { await load() }
    }

    private func load() async {
        do {
            words = try await model.taskWords(botId, taskId: task.id, opened: !counted)
            counted = true
        } catch is CancellationError {
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Who said it and when, over the words.
private struct SaidWords: View {
    let said: TaskWords.Said
    let bot: String

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            Text(verbatim: [said.who(bot: bot), said.at.map { RelativeTime.separator(Date(milliseconds: $0)) }].compactMap(\.self).joined(separator: " · "))
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
            Text(verbatim: said.text)
                .font(.body)
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The task whose details show.
struct TaskWordsTarget: Identifiable {
    let task: WorkTask
    var id: String { task.id }
}
