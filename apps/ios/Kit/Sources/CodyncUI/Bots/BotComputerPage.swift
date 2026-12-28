import CodyncKit
import SwiftUI

/// The details sheet's Computer page: the computer the bot runs on, its state and a live picture of its
/// screen to watch the bot work, whether the bot may use the computer and whether it has a browser of its own; under it
/// the user's other computers the bot could work on (`OtherComputersSection`).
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
            if let browser = model.hello?.browser, let bot = model.bots[botId] {
                BrowserSwitch(browser: browser, bot: bot, isOn: Binding(get: { bot.browser == true }, set: { model.setBrowser(bot, $0) }))
                    .disabled(model.isOffline)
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
