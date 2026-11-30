import CodyncKit
import SwiftUI

/// What the thread's ring stands for, from a tap on it: how full its conversation is, what its agent's plan has left
/// (when the computer reads it), and whether the computer holds the bot to one thread at a time for it.
struct ThreadUsageSheet: View {
    let botId: String
    /// The task as its page has it; the bot's own copy is read while it carries one.
    let task: WorkTask
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = model.bots[botId]
        let task = bot?.work.first { $0.id == self.task.id } ?? self.task
        VStack(spacing: 0) {
            ModalHeader("Usage") { EmptyView() }
            CardForm {
                if let context = task.context {
                    CardSection("Context") {
                        HStack(spacing: 16) {
                            ContextRing(context: context, size: 52)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
                                    .font(.body.weight(.semibold))
                                    .foregroundStyle(Palette.text)
                                Text(context.line()).font(.footnote).foregroundStyle(Palette.secondary)
                            }
                            Spacer(minLength: 0)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("thread-usage-context")
                    }
                }
                if let bot, let agent = task.agent(of: bot),
                   let reading = model.usage.login(agent: agent, profile: task.runningLogin), !reading.login.limits.isEmpty {
                    // A reading the computer couldn't refresh says so, as the Usage tab does.
                    CardSection(L10n.fill(L10n.tr("{agent} plan"), ["agent": reading.provider.name]),
                                footer: reading.login.isOutOfDate ? "Out of date" : nil) {
                        VStack(alignment: .leading, spacing: 14) {
                            ForEach(reading.login.limits) { window in PlanWindowRow(window: window) }
                        }
                    }
                }
                if bot?.work.heldByUsage == true {
                    // ponytail: links to the usage guard's off switch once that setting ships.
                    Label(L10n.tr("Running one thread at a time: near the usage limit"), systemImage: "pause.circle")
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                        .accessibilityIdentifier("thread-usage-held")
                }
            }
        }
        .background(Palette.background)
        .presentationDetents([.medium])
        .tracked(.screenViewed(.threadUsage))
    }
}

/// One plan window: its name and when it resets, how much is used, and the ticks.
private struct PlanWindowRow: View {
    let window: UsageWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(L10n.tr(window.title)).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                Spacer()
                Text(window.reading).font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
            }
            UsageTicks(percent: window.percent, tint: window.percent >= Double(WorkTask.Context.nearFull) ? Palette.attention : Palette.text,
                       height: 10, full: Palette.attention)
            if let reset = window.resetsShort() {
                Text(L10n.resetLine(reset)).font(.caption).foregroundStyle(Palette.tertiary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}
