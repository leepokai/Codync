import CodyncKit
import Foundation

/// The bot's other computers, read and changed on its computer (the host asks them): the Computer page's Other
/// computers and the new thread's folder picker.
extension BotStore {
    /// Asking again is harmless, so a dropped link retries.
    func botComputers(_ botId: String) async throws -> BotComputers {
        try await withLink(replay: true) { try await $0.botComputers(botId: botId) }
    }

    /// The list as it stands after `change`. A change is asked of that computer once: a retry could stack requests.
    func setBotComputer(_ change: BotComputerChange) async throws -> BotComputers {
        try await withLink { try await $0.setBotComputer(change) }
    }

    func stopRemoteWork(botId: String, computer: String, job: String) async throws {
        try await withLink(replay: true) { try await $0.stopRemoteWork(botId: botId, computer: computer, job: job) }
    }

    /// The folders in `path` on that computer (nil: those the bot was granted there).
    func remoteBrowse(botId: String, computer: String, path: String?) async throws -> [String] {
        try await withLink(replay: true) { try await $0.remoteBrowse(botId: botId, computer: computer, path: path) }
    }
}
