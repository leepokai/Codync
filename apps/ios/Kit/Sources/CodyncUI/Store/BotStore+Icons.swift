import CodyncKit
import Foundation
import os

extension BotStore {
    /// Stores a bot the host sent, with its custom icon.
    @discardableResult
    func putHostBot(_ bot: Bot) -> Bot {
        olderThreads.keep(bot.id, was: bots[bot.id]?.work ?? [], now: bot.work)
        // What was said meanwhile is read again once its computer answers.
        if let owner = bot.ownedBy, owner.reach != .here { groupsToRead.insert(bot.id) }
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
        icons = updated
        let redrawn = bots.compactMap { id, bot in withIcon(bot).customIcon != bot.customIcon ? id : nil }
        for id in redrawn { bots[id] = bots[id].map(withIcon) }
        // Off the main thread, the references first, then the PNGs none of them names any more; the Live Activities
        // read the reference from disk, so they hear of the new icon only once it's written.
        BackgroundWrite.enqueue("Save icons", {
            let log = Logger(subsystem: "com.pokai.Codync", category: "CustomIcon")
            for target in changed {
                do {
                    try ActivityIconCache.writeReference(updated[target], computerId: computerId, botId: String(target.dropFirst(4)), context: context)
                } catch { log.error("Cannot cache activity icon: \(error.localizedDescription)") }
            }
            do { try ActivityIconCache.prune(context: context) }
            catch { log.error("Cannot prune activity icons: \(error.localizedDescription)") }
        }, then: { [weak self] in
            guard let self else { return }
            for id in redrawn { if let bot = bots[id] { onBotUpdated?(bot) } }
        })
        onRosterChanged?()
    }
}
