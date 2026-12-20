import Foundation

public extension HostClient {
    func usage(refresh: Bool = false) async throws -> Usage {
        try await call("usage", ["refresh": refresh])
    }

    /// Whether this computer lists one agent's limits.
    func setUsageShown(_ id: String, shown: Bool) async throws -> Usage {
        struct Body: Encodable { var id: String; var shown: Bool }
        return try await call("setUsageShown", Body(id: id, shown: shown))
    }

    func setUsageOrder(_ ids: [String]) async throws -> Usage {
        try await call("setUsageOrder", ["ids": ids])
    }

    /// A chat's Context sheet: occupancy, last turn, and with `detail` the series and folds.
    func sessionContext(botId: String, threadId: String? = nil, detail: Bool = true) async throws -> SessionContext {
        struct Body: Encodable { var botId: String; var threadId: String?; var detail: Bool }
        return try await call("sessionContext", Body(botId: botId, threadId: threadId, detail: detail))
    }

    /// Tokens and cache of the last `days` (1, 7 or 30).
    func usageInsight(days: Int = 7, botId: String? = nil) async throws -> UsageInsight {
        struct Body: Encodable { var days: Int; var botId: String? }
        return try await call("usageInsight", Body(days: days, botId: botId))
    }
}
