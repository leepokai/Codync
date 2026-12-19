import Foundation

/// Where a bot's setting comes from when Codync doesn't own it (`Bot.idleCompactionFrom`, `Bot.cacheWarmingFrom`).
public enum SettingSource: String, Codable, Hashable, Sendable {
    /// The user's own agent config: shown, not changed in Codync.
    case agent
}

/// A switch below the sizes of the *Summarize long chats* menu: Codync's idle compaction, or the agent's keep-warm pings.
public struct CacheSwitch: Equatable, Sendable {
    public enum Kind: Sendable { case idleCompaction, cacheWarming }

    public let kind: Kind
    /// On; false where its state is unknown.
    public let on: Bool
    /// The user's agent config decides it: shown, not changed.
    public let fromAgent: Bool

    /// Its name, a phrase to look up.
    public var title: String {
        switch kind {
        case .idleCompaction: "Compact while idle"
        case .cacheWarming: "Keep the cache warm"
        }
    }

    /// What it does, or where it's set instead: a phrase to look up.
    public var detail: String {
        if fromAgent { return "From your agent's settings" }
        return switch kind {
        case .idleCompaction: "Recommended. Summarizes a long chat before its cache expires, so the next message costs less."
        case .cacheWarming: "Recommended off. The agent sends its own requests to keep the cache from expiring, which uses your plan."
        }
    }
}

public extension BotDraft {
    /// The menu's switches for `bot`, idle compaction first, each where the host offers it: on as this draft has it, or
    /// as the bot has it where the agent's config decides.
    func cacheSwitches(of bot: Bot) -> [CacheSwitch] {
        var rows: [CacheSwitch] = []
        if let saved = bot.idleCompaction {
            let agent = bot.idleCompactionFrom == .agent
            rows.append(CacheSwitch(kind: .idleCompaction, on: agent ? saved : idleCompaction ?? saved, fromAgent: agent))
        }
        if bot.cacheWarming != nil || bot.cacheWarmingFrom != nil {
            let agent = bot.cacheWarmingFrom == .agent
            let saved = bot.cacheWarming ?? false
            rows.append(CacheSwitch(kind: .cacheWarming, on: agent ? saved : cacheWarming ?? saved, fromAgent: agent))
        }
        return rows
    }

    /// Turns one of the menu's switches on or off.
    mutating func set(_ kind: CacheSwitch.Kind, _ on: Bool) {
        switch kind {
        case .idleCompaction: idleCompaction = on
        case .cacheWarming: cacheWarming = on
        }
    }
}
