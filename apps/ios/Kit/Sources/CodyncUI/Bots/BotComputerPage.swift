import CodyncKit
import SwiftUI

/// The details sheet's Computer page: the computer the bot runs on, its state and a live picture of its
/// screen to watch the bot work, and whether the bot may use the computer; under it the user's other computers the
/// bot could work on (`OtherComputersSection`).
struct BotComputerPage: View {
    let botId: String
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            VStack(alignment: .leading, spacing: Space.s12) {
                header
                ScreenPreview(botId: botId)
            }
            .outlinedCard()
            if let screen = model.screen, let bot = model.bots[botId] {
                SwitchRow("Use the computer",
                          detail: screen.computerUseNote,
                          isOn: Binding(get: { bot.computer }, set: { model.setComputer(bot, $0) }))
                    .disabled(model.isOffline || (screen.computerUseImpossible && !bot.computer))
                    .outlinedCard()
            }
            OtherComputersSection(botId: botId)
        }
        .tracked(.screenViewed(.botComputer))
    }

    private var header: some View {
        HStack(spacing: Space.s8) {
            ComputerBadge(model.computer, size: 20)
            WordsRow {
                Text(model.hostName)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
            } beside: {
                Text(L10n.tr(model.connectionLabel))
                    .font(.subheadline)
                    .foregroundStyle(Palette.secondary)
            }
        }
    }
}
