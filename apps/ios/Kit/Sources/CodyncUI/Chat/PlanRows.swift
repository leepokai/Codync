import CodyncKit
import SwiftUI

// The pieces a plan thread adds to the chat and to the thread page (docs/features/plan-threads.md, "The plan thread").

/// A notice that opens something of a plan's: in the bot's chat `Planning · …` and `Working from plan · …` (the plan
/// thread), in a plan thread `Plan saved · v3 · …` (that version of the plan); or the bot a `Created bot …` notice names.
/// Quiet, like any notice, with its icon.
struct PlanNoticeRow: View {
    let text: String
    let icon: String
    var identifier = "plan-notice"
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            Label {
                Text(verbatim: text).lineLimit(2)
            } icon: {
                Image(systemName: icon)
            }
            .font(.footnote)
            .foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityIdentifier(identifier)
    }
}

/// The chat's last messages a plan thread opened with, folded above its topic as "From the chat", the way a thread's
/// told block folds.
struct PlanContextFold: View {
    let text: String
    @Binding var isExpanded: Bool

    var body: some View {
        Disclosure(isExpanded: $isExpanded) {
            Text(verbatim: text)
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .copyActions(text)
                .transition(.opacity)
        } label: {
            Text(L10n.tr("From the chat")).font(.footnote.weight(.medium)).foregroundStyle(Palette.secondary)
        }
        .padding(.vertical, Space.s6)
        .accessibilityIdentifier("plan-context")
    }
}

/// Under a plan thread's title: `Planning · read only`, with how the thread stands as its mark; a tap says what holds
/// the agent, where the host says the OS sandbox does (no tap elsewhere).
struct PlanReadOnlyLine: View {
    let task: WorkTask
    @State private var explaining = false

    var body: some View {
        Group {
            if let explanation = task.planHoldExplanation {
                Button { explaining = true } label: { line }
                    .buttonStyle(PressScale())
                    .notice("Read only", isPresented: $explaining, message: explanation)
            } else {
                line.accessibilityElement(children: .ignore)
            }
        }
        .accessibilityLabel(L10n.tr(WorkTask.planReadOnlyLine))
        .accessibilityValue(L10n.tr(task.status.word))
        .accessibilityIdentifier("plan-read-only")
    }

    /// Its own words are never cut: a narrow phone's bar says the shorter ones, then the mark alone.
    private var line: some View {
        HStack(spacing: Space.s6) {
            WorkMark(status: task.status)
            ViewThatFits(in: .horizontal) {
                Text(L10n.tr(WorkTask.planReadOnlyLine))
                Text(L10n.tr("Read only"))
                Color.clear.frame(width: 0, height: 0)
            }
            .font(.footnote).foregroundStyle(Palette.secondary).lineLimit(1)
        }
    }
}

/// The plan in a plan thread's header capsule: `doc.text` and its latest version (`v3`); a tap opens it.
struct PlanButton: View {
    let doc: PlanVersion
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: Space.s4) {
                Image(systemName: "doc.text")
                Text(verbatim: doc.label).font(.subheadline.weight(.medium)).monospacedDigit()
            }
        }
        .accessibilityLabel(L10n.tr("Plan"))
        .accessibilityValue(doc.label)
        .help(L10n.tr("Plan"))
        .accessibilityIdentifier("thread-plan")
    }
}

/// Under a thread's bar, its plan links: on a plan one `Working · <title>` line per working thread started from it, on
/// a working thread `From plan · <title> · v3`; a tap opens that thread.
struct PlanLinkLines: View {
    let links: PlanLinks
    let open: (WorkTask) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s2) {
            ForEach(links.working) { task in
                line(PlanLinks.workingLine(task), icon: "arrow.turn.down.right", task: task)
            }
            if let from = links.from {
                line(PlanLinks.fromLine(from.plan, version: from.version), icon: SlashCommands.plan.icon, task: from.plan)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.s20)
        .padding(.vertical, Space.s6)
    }

    private func line(_ text: String, icon: String, task: WorkTask) -> some View {
        Button { open(task) } label: {
            HStack(spacing: Space.s6) {
                Image(systemName: icon).font(.caption)
                Text(verbatim: text).font(.footnote).lineLimit(1)
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
            }
            .foregroundStyle(Palette.secondary)
            .frame(minHeight: 32)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityIdentifier("plan-link")
    }
}
