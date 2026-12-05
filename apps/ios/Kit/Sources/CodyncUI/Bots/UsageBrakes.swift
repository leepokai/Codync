import CodyncKit
import SwiftUI

/// A bot's Usage limits section: its usage brakes, each off by default, with the usage percent it starts at
/// (docs/features/usage-limits.md#usage-brakes). Only the brakes the host has (its bots say).
struct UsageBrakes: View {
    @Binding var draft: BotDraft

    var body: some View {
        if draft.slowNearLimit != nil || draft.pauseNearLimit != nil {
            CardSection("Usage limits", fold: "bot.usage") {
                brake("brake-slow", "Slow down near usage limit",
                      detail: "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.",
                      on: \.slowNearLimit, percent: \.slowNearLimitPercent)
                brake("brake-pause", "Pause bot-to-bot work near usage limit",
                      detail: "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.",
                      on: \.pauseNearLimit, percent: \.pauseNearLimitPercent)
            }
            .animation(Motion.layout, value: [draft.slowNearLimit, draft.pauseNearLimit])
        }
    }

    /// One brake: its switch, and while it's on, the percent it starts at; `id` names that Starts at row, so a test
    /// reaches its stepper, not Threads at once's (Android's `brakeRow`).
    @ViewBuilder
    private func brake(_ id: String, _ title: String, detail: String, on: WritableKeyPath<BotDraft, Bool?>,
                       percent: WritableKeyPath<BotDraft, Int?>) -> some View {
        if let isOn = draft[keyPath: on] {
            SwitchRow(title, detail: detail, isOn: Binding(get: { isOn }, set: { draft[keyPath: on] = $0 }))
            if isOn, let at = draft[keyPath: percent] {
                ValueRow("Starts at") {
                    HStack(spacing: 10) {
                        Text(verbatim: "\(at)%").monospacedDigit().foregroundStyle(Palette.text)
                        Stepper(L10n.tr("Starts at"), value: Binding(get: { at }, set: { draft[keyPath: percent] = $0 }),
                                in: Bot.brakePercents, step: Bot.brakeStep)
                            .labelsHidden()
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(id)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }
}
