import CodyncKit
import SwiftUI

/// A bot's work, directly above the composer: how much goes on (the one task: what it does,
/// since when) and, with one task live, Stop. Tapping the words opens the bot's details.
struct WorkCapsule: View {
    let botId: String
    let work: WorkSections
    let open: () -> Void
    @Environment(BotStore.self) private var model
    /// The task Stop asked about: the one it stops, whatever started since.
    @State private var stopping: String?
    @State private var confirmingStop = false

    private var mark: WorkTask.Status {
        !work.needsYou.isEmpty ? .needsYou : work.working.isEmpty ? .waiting : .working
    }

    var body: some View {
        HStack(spacing: Space.s4) {
            Button(action: open) {
                HStack(spacing: Space.s8) {
                    WorkMark(status: mark)
                    Text(work.capsuleLabel())
                        .font(.subheadline)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    if let since = work.solo?.startedAt {
                        Text(Date(milliseconds: since), style: .timer)
                            .font(.footnote.monospacedDigit())
                            .foregroundStyle(Palette.tertiary)
                    }
                }
                // As wide as the composer under it: the words start at the left, Stop sits at the right.
                .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressScale())
            .accessibilityHint(L10n.tr("Details"))
            if let task = work.stoppable {
                IconButton("Stop", systemImage: "stop.fill") {
                    stopping = task.id
                    confirmingStop = true
                }
            }
        }
        .padding(.leading, Space.s14)
        .padding(.trailing, work.stoppable == nil ? Space.s14 : Space.s2)
        .glass(in: Capsule())
        .padding(.horizontal, Space.s16)
        .stopWorkDialog(isPresented: $confirmingStop) {
            if let stopping { model.stopWork(botId, task: stopping) }
        }
    }
}

extension View {
    /// Asks once before a task is stopped.
    func stopWorkDialog(isPresented: Binding<Bool>, stop: @escaping () -> Void) -> some View {
        confirmation("Stop this task?", isPresented: isPresented, message: "What it already changed stays.") {
            [DialogAction("Stop", destructive: true, action: stop)]
        }
    }
}
