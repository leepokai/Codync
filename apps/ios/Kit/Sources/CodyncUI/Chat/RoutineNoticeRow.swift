import CodyncKit
import SwiftUI

/// A routine's line in the chat, which opens the routine; a failed run the user can run again has a retry button.
/// `count` runs in a row share one line.
struct RoutineNoticeRow: View {
    let entry: Entry
    var count = 1
    let open: () -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(spacing: Space.s8) {
            Button {
                Analytics.shared.capture(.routineNoticeOpened(count: count))
                open()
            } label: {
                Label { title } icon: { Image(systemName: "clock.arrow.circlepath") }
                    .font(.footnote).foregroundStyle(Palette.secondary).padding(.vertical, Space.s10)
            }
            .buttonStyle(.plain)
            if entry.data.retry == true {
                if model.answering[entry.id] != nil {
                    Spinner(size: 12)
                } else {
                    IconButton("Try again", systemImage: "arrow.clockwise") { model.retryRoutineRun(entry) }
                }
            }
        }
        .frame(maxWidth: .infinity)
    }

    private var title: Text {
        let name = Text(verbatim: L10n.tr(entry.data.text ?? "Routine"))
        guard count > 1 else { return name }
        let runs = Text(verbatim: "(\(count))").monospacedDigit().foregroundStyle(Palette.tertiary)
        return Text("\(name) \(runs)")
    }
}
