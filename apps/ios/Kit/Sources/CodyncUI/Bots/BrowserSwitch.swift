import CodyncKit
import SwiftUI

/// Whether a bot has a browser of its own, and while it is on how the browser's download goes. With `bot` (a saved one) it
/// also offers to open it, to sign in before the bot needs it, and to delete what the bot keeps in it.
struct BrowserSwitch: View {
    let browser: BrowserState
    var bot: Bot?
    @Binding var isOn: Bool
    @Environment(BotStore.self) private var model
    @State private var confirming = false
    @State private var opening = false
    @State private var viewing = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            SwitchRow("Browser", detail: browser.note, isOn: $isOn.animation(Motion.layout))
                .disabled(!browser.supported && !isOn)
            if isOn { state.transition(.opacity) }
            if isOn, let bot, let prefs = browser.preferences {
                SwitchRow("Sign-in reminders", isOn: Binding(
                    get: { !prefs.mutedBots.contains(bot.id) }, set: { model.setBrowserReminders(bot.id, on: $0) }))
                    .disabled(model.isOffline)
                SwitchRow("Keep idle tabs for 30 minutes",
                          detail: "Applies to all bots on this computer. When off, idle tabs close after 10 minutes.",
                          isOn: Binding(get: { prefs.idleMinutes == 30 }, set: { model.setBrowserIdle($0 ? 30 : 10) }))
                    .disabled(model.isOffline)
            }
        }
        .animation(Motion.layout, value: browser.setup.state)
    }

    @ViewBuilder private var state: some View {
        if let percent = browser.downloading {
            line(L10n.fill(L10n.tr("Downloading the browser: {percent}%"), ["percent": "\(percent)"])) { Spinner(size: 12).frame(width: 36, height: 36) }
        } else if let failure = browser.failure {
            line(L10n.tr(failure), color: Palette.danger) {
                IconButton("Try again", systemImage: "arrow.clockwise") { model.installBrowser() }
            }
        } else if let bot {
            line(L10n.tr("Browser data")) {
                if opening {
                    Spinner(size: 12).frame(width: 36, height: 36)
                } else {
                    IconButton("Open the browser", systemImage: "globe") { open(bot) }
                }
                IconButton("Delete browser data", systemImage: "trash") { confirming = true }
            }
            .confirmation("Delete browser data?", isPresented: $confirming, message: L10n.fill(
                L10n.tr("{name} is signed out of every site, and its cookies and downloads are deleted. This can't be undone."), ["name": bot.name]
            )) {
                [DialogAction("Delete", destructive: true) { model.deleteBrowserData(bot) }]
            }
            .codyncSheet(isPresented: $viewing) { BrowserView(id: bot.id, name: bot.name) }
        }
    }

    private func open(_ bot: Bot) {
        opening = true
        Task {
            if await model.startBrowser(bot.id) { viewing = true }
            opening = false
        }
    }

    private func line(_ text: String, color: Color = Palette.secondary, @ViewBuilder beside: () -> some View) -> some View {
        HStack(spacing: Space.s8) {
            Text(text).font(.footnote).foregroundStyle(color).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: Space.s8)
            beside()
        }
    }
}
