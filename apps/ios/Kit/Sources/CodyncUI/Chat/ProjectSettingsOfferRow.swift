import CodyncKit
import SwiftUI

/// The chat's offer of its default project's agent settings: the notice's text, then Use project settings / Not now
/// while the bot is asked, or the answer once given (`EntryData.projectSettingsPrompt`).
struct ProjectSettingsOfferRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let prompt = entry.data.projectSettingsPrompt(bot: model.bots[entry.botId])
        VStack(spacing: Space.s8) {
            Text(L10n.tr(entry.data.text ?? ""))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            switch prompt {
            case .offer:
                actions.transition(.opacity)
            case .answered(let on):
                Text(L10n.tr(on ? "Using the project's agent settings" : "Not using the project's agent settings"))
                    .font(.caption)
                    .foregroundStyle(Palette.tertiary)
                    .transition(.opacity)
            case nil:
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: prompt)
    }

    @ViewBuilder private var actions: some View {
        if model.answering[entry.id] != nil {
            Spinner(size: 14)
        } else {
            WrapLayout(spacing: Space.s10) {
                Button(L10n.tr("Use project settings")) { model.answerProjectSettings(entry, on: true) }
                    .buttonStyle(.primary)
                Button(L10n.tr("Not now")) { model.answerProjectSettings(entry, on: false) }
                    .buttonStyle(.secondary)
            }
        }
    }
}
