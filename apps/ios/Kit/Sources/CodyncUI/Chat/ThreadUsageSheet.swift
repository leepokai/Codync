import CodyncKit
import SwiftUI

/// What the thread's ring stands for, from a tap on it: every window of the plan the thread's account runs on (5-hour,
/// weekly, a model's own week) with when each resets, then how full its conversation is, and whether the computer holds
/// the bot to one thread at a time for it.
struct ThreadUsageSheet: View {
    let botId: String
    /// The task as its page has it; the bot's own copy is read while it carries one.
    let task: WorkTask
    @Environment(BotStore.self) private var model
    @State private var insight: SessionContext?

    var body: some View {
        let bot = model.bots[botId]
        let task = bot?.work.first { $0.id == self.task.id } ?? self.task
        VStack(spacing: 0) {
            ModalHeader("Usage") { EmptyView() }
            CardForm {
                if let bot, let agent = task.agent(of: bot),
                   let reading = model.usage.login(agent: agent, profile: task.runningLogin), !reading.login.limits.isEmpty {
                    // A reading the computer couldn't refresh says so, as the Usage tab does.
                    CardSection(L10n.fill(L10n.tr("{agent} plan"), ["agent": reading.provider.name]),
                                footer: reading.login.isOutOfDate ? "Out of date" : nil) {
                        VStack(alignment: .leading, spacing: 14) {
                            ForEach(reading.login.limits) { window in PlanWindowRow(window: window) }
                        }
                        .accessibilityIdentifier("thread-usage-plan")
                    }
                }
                if let context = task.context ?? insight?.occupancy {
                    CardSection("Context") {
                        HStack {
                            Text(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(Palette.text)
                            Spacer()
                            Text(context.line()).font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("thread-usage-context")
                    }
                }
                if let insight {
                    CardSection("Cache") {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(L10n.tr(insight.lastTurn?.cacheLine ?? "No cache reading"))
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(Palette.text)
                            if let rate = insight.sessionHitRate ?? insight.lastTurn?.hitRate {
                                Text(L10n.fill(L10n.tr("{percent}% cache hit"), ["percent": String(Int((rate * 100).rounded()))]))
                                    .font(.footnote.monospacedDigit())
                                    .foregroundStyle(Palette.secondary)
                            }
                        }
                        .accessibilityIdentifier("thread-usage-cache")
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
        .task {
            guard let thread = task.thread, let client = model.client else { return }
            insight = try? await client.sessionContext(botId: botId, threadId: thread, detail: false)
        }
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
            // The ring's colors: ink, amber past the host's fixed 75%, coral used up.
            let tint = PlanRing.Level(percent: window.percent).tint
            UsageTicks(percent: window.percent, tint: tint, height: 10, full: tint)
            if let reset = window.resetsShort() {
                Text(L10n.resetLine(reset)).font(.caption).foregroundStyle(Palette.tertiary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}
