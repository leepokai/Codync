import Foundation

// MARK: - A bot's own browser

public extension HostClient {
    /// Downloads the browser of this computer's bots, or tries that again.
    func installBrowser() async throws {
        let _: Empty = try await call("browserInstall", [String: String]())
    }

    /// Deletes what the bot kept in its browser.
    func deleteBrowserData(botId: String) async throws {
        let _: Empty = try await call("browserDeleteData", ["botId": botId])
    }

    /// What there is to see in the tab of chat or thread `botId` once it isn't picture `after` any more; waits up to 10 s.
    func browserFrame(botId: String, after: UInt64) async throws -> BrowserFrame {
        struct Body: Encodable { var botId: String; var after: UInt64 }
        return try await call("browserFrame", Body(botId: botId, after: after))
    }

    /// What the user did there, in order.
    func browserInput(botId: String, _ inputs: [BrowserInput]) async throws {
        struct Body: Encodable { var botId: String; var inputs: [BrowserInput] }
        let _: Empty = try await call("browserInput", Body(botId: botId, inputs: inputs))
    }

    func controlBrowser(botId: String, take: Bool) async throws {
        struct Body: Encodable { var botId: String; var take: Bool }
        let _: Empty = try await call("browserControl", Body(botId: botId, take: take))
    }

    func openBrowser(botId: String) async throws {
        let _: Empty = try await call("browserOpen", ["botId": botId], timeout: 60)
    }

    func stopBrowser(botId: String) async throws {
        let _: Empty = try await call("browserStop", ["botId": botId])
    }
}
