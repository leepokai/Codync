import Foundation

// MARK: - The bot's other computers

/// The bot's Computer page's Other computers (`botComputers`, `setBotComputer`, …). The host asks those computers
/// while it answers (up to 10 s each, 15 s more for what the bot runs there), so these wait longer than a call does.
public extension HostClient {
    /// How long asking the other computers may take: the host's own limits, with room for the link.
    static let remoteComputersTimeout: TimeInterval = 45

    func botComputers(botId: String) async throws -> BotComputers {
        try await call("botComputers", ["botId": botId], timeout: Self.remoteComputersTimeout)
    }

    /// The list again, as it stands after the change.
    func setBotComputer(_ change: BotComputerChange) async throws -> BotComputers {
        try await call("setBotComputer", change, timeout: Self.remoteComputersTimeout)
    }

    /// Stops one of the bot's jobs on that computer.
    func stopRemoteWork(botId: String, computer: String, job: String) async throws {
        struct Body: Encodable { var botId, computer, id: String }
        let _: JSONValue = try await call("stopRemoteWork", Body(botId: botId, computer: computer, id: job),
                                         timeout: Self.remoteComputersTimeout)
    }

    /// The folders in `path` there (nil: the folders the bot was granted). Only inside what that computer allows.
    func remoteBrowse(botId: String, computer: String, path: String?) async throws -> [String] {
        struct Body: Encodable { var botId, computer: String; var path: String? }
        struct Res: Decodable { var folders: [String]? }
        let res: Res = try await call("remoteBrowse", Body(botId: botId, computer: computer, path: path),
                                      timeout: Self.remoteComputersTimeout)
        return res.folders ?? []
    }
}
