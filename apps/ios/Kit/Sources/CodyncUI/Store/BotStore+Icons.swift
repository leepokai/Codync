import CodyncKit
import Foundation
import os

extension BotStore {
    /// Stores a bot the host sent, with its custom icon.
    @discardableResult
    func putHostBot(_ bot: Bot) -> Bot {
        olderThreads.keep(bot.id, was: bots[bot.id]?.work ?? [], now: bot.work)
        let bot = withIcon(bot)
        bots[bot.id] = bot
        return bot
    }

    /// Icons sync apart from bots, so no bot the host sends carries its custom icon.
    private func withIcon(_ bot: Bot) -> Bot {
        var bot = bot
        bot.customIcon = icons["bot:\(bot.id)"]
        return bot
    }

    func applyIcons(_ updated: [String: CustomIcon], revision: Int64 = 0) {
        guard revision >= iconsRevision else { return }
        iconsRevision = revision
        guard icons != updated else { return }
        let changed = Set(icons.keys).union(updated.keys).filter { $0.hasPrefix("bot:") && icons[$0] != updated[$0] }
        let (computerId, context) = (computer.id, storage.id)
        // Off the main thread, the references first, then the PNGs none of them names any more.
        BackgroundWrite.enqueue("Save icons") {
            let log = Logger(subsystem: "com.pokai.Codync", category: "CustomIcon")
            for target in changed {
                do {
                    try ActivityIconCache.writeReference(updated[target], computerId: computerId, botId: String(target.dropFirst(4)), context: context)
                } catch { log.error("Cannot cache activity icon: \(error.localizedDescription)") }
            }
            do { try ActivityIconCache.prune(context: context) }
            catch { log.error("Cannot prune activity icons: \(error.localizedDescription)") }
        }
        icons = updated
        for (id, bot) in bots {
            let next = withIcon(bot)
            guard next.customIcon != bot.customIcon else { continue }
            bots[id] = next
            onBotUpdated?(next)
        }
        onRosterChanged?()
    }
}
