import CodyncKit
import SwiftUI

/// Usage in a thread's ⋯: every window of the plan the thread's account runs on (5-hour, weekly, a model's own week) with
/// when each resets, then how full its conversation is, and whether the computer holds the bot to one thread at a time
/// for it.
struct ThreadUsageSheet: View {
    let botId: String
    /// The task as its page has it; the bot's own copy is read while it carries one.
    let task: WorkTask
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = model.bot(botId)
        let task = bot?.work.first { $0.id == self.task.id } ?? self.task
        VStack(spacing: 0) {
            ModalHeader("Usage") { EmptyView() }
            CardForm {
                if let bot, let agent = task.agent(of: bot),
                   let reading = model.usage.login(agent: agent, profile: task.runningLogin), !reading.login.limits.isEmpty {
                    // A reading the computer couldn't refresh says so, as the Usage tab does.
                    CardSection(L10n.fill(L10n.tr("{agent} plan"), ["agent": reading.provider.name]),
                                footer: reading.login.isOutOfDate ? "Out of date" : nil) {
                        VStack(alignment: .leading, spacing: Space.s14) {
                            ForEach(reading.login.limits) { window in PlanWindowRow(window: window) }
                        }
                        .accessibilityIdentifier("thread-usage-plan")
                    }
                }
                if let context = task.context {
                    CardSection("Context") {
                        WordsRow {
                            Text(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(Palette.text)
                        } beside: {
                            Text(context.line()).font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("thread-usage-context")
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
        VStack(alignment: .leading, spacing: Space.s6) {
            WordsRow {
                Text(L10n.tr(window.title)).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
            } beside: {
                Text(window.reading).font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
            }
            let tint = PlanRing.Level(percent: window.percent).tint
            UsageTicks(percent: window.percent, tint: tint, height: 10, full: tint)
            if let reset = window.resetsShort() {
                Text(L10n.resetLine(reset)).font(.caption).foregroundStyle(Palette.tertiary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private extension PlanRing.Level {
    /// A plan window's color: ink, amber past the host's fixed 75%, coral used up.
    var tint: Color {
        switch self {
        case .low: Palette.text
        case .near: Palette.attention
        case .exhausted: Palette.dotFailed
        }
    }
}
