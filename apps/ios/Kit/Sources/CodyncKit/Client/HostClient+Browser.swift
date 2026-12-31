import Foundation

// MARK: - A bot's own browser

public struct BrowserGrant: Decodable, Sendable {
    public var lease: String?
}

public extension HostClient {
    func setBrowserReminders(botId: String, reminders: Bool) async throws {
        struct Body: Encodable { var botId: String; var reminders: Bool }
        let _: Empty = try await call("browserPreferences", Body(botId: botId, reminders: reminders))
    }

    func setBrowserIdle(minutes: Int) async throws {
        let _: Empty = try await call("browserPreferences", ["idleMinutes": minutes])
    }

    /// Downloads the browser of this computer's bots, or tries that again.
    func installBrowser() async throws {
        let _: Empty = try await call("browserInstall", [String: String]())
    }

    /// Deletes what the bot kept in its browser.
    func deleteBrowserData(botId: String) async throws {
        let _: Empty = try await call("browserDeleteData", ["botId": botId])
    }

    /// What there is to see in the tab of chat or thread `botId` once it isn't picture `after` any more; waits up to 10 s.
    func browserFrame(botId: String, after: UInt64, instance: String?, lease: String?) async throws -> BrowserFrame {
        struct Body: Encodable { var botId: String; var after: UInt64; var instance: String?; var lease: String? }
        return try await call("browserFrame", Body(botId: botId, after: after, instance: instance, lease: lease))
    }

    /// What the user did there, in order.
    func browserInput(botId: String, _ inputs: [BrowserInput], lease: String?) async throws {
        struct Body: Encodable { var botId: String; var inputs: [BrowserInput]; var lease: String? }
        let _: Empty = try await call("browserInput", Body(botId: botId, inputs: inputs, lease: lease))
    }

    func controlBrowser(botId: String, take: Bool, instance: String?, lease: String?) async throws -> BrowserGrant {
        struct Body: Encodable { var botId: String; var take: Bool; var instance: String?; var lease: String? }
        return try await call("browserControl", Body(botId: botId, take: take, instance: instance, lease: lease))
    }

    func openBrowser(botId: String, lease: String?) async throws -> BrowserGrant {
        struct Body: Encodable { var botId: String; var lease: String?; var leased = true }
        return try await call("browserOpen", Body(botId: botId, lease: lease), timeout: 60)
    }

    func stopBrowser(botId: String, instances: [String: String]?) async throws {
        struct Body: Encodable { var botId: String; var instances: [String: String]? }
        let _: Empty = try await call("browserStop", Body(botId: botId, instances: instances))
    }

    func closeBrowserTab(botId: String, instance: String, tab: String) async throws {
        let _: Empty = try await call("browserCloseTab", ["botId": botId, "instance": instance, "tab": tab])
    }
}
