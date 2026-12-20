import Foundation

/// How full a conversation is: the same pair a thread's work row already carries.
public typealias ContextOccupancy = WorkTask.Context

/// Last turn's cache, as the host keeps it. Counts stay on the computer.
public struct TurnUsage: Codable, Hashable, Sendable {
    public var at: Int64
    public var inputTokens: Int64
    public var cachedReadTokens: Int64
    public var cachedWriteTokens: Int64
    public var outputTokens: Int64
    /// `read`, `cold` or `none`.
    public var cache: String
    public var hitRate: Double?

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        at = try c.decodeIfPresent(Int64.self, forKey: .at) ?? 0
        inputTokens = try c.decodeIfPresent(Int64.self, forKey: .inputTokens) ?? 0
        cachedReadTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedReadTokens) ?? 0
        cachedWriteTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedWriteTokens) ?? 0
        outputTokens = try c.decodeIfPresent(Int64.self, forKey: .outputTokens) ?? 0
        cache = try c.decodeIfPresent(String.self, forKey: .cache) ?? "none"
        hitRate = try c.decodeIfPresent(Double.self, forKey: .hitRate)
    }

    /// The cache in words: a phrase to look up.
    public var cacheLine: String {
        switch cache {
        case "read": "Cache read"
        case "cold": "Cache cold"
        default: "No cache reading"
        }
    }
}

/// The live cache TTL of the bot's current session.
public struct CacheTtlHead: Codable, Hashable, Sendable {
    public var warmFor: Int64?
    public var coldAfter: Int64?
    public var source: String?

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        warmFor = try c.decodeIfPresent(Int64.self, forKey: .warmFor)
        coldAfter = try c.decodeIfPresent(Int64.self, forKey: .coldAfter)
        source = try c.decodeIfPresent(String.self, forKey: .source)
    }
}

/// One occupancy point of a session.
public struct OccupancyPoint: Codable, Hashable, Sendable {
    public var at: Int64
    public var used: Int64
    public var size: Int64
}

/// One event that changed the window.
public struct ContextEvent: Codable, Hashable, Sendable, Identifiable {
    public var at: Int64
    public var kind: String
    public var usedBefore: Int64?
    public var sizeBefore: Int64?
    public var usedAfter: Int64?
    public var sizeAfter: Int64?
    public var cache: String?

    public var id: String { "\(at)-\(kind)" }
}

/// One path the agent touched.
public struct FileActivity: Codable, Hashable, Sendable, Identifiable {
    public var path: String
    public var read: Int
    public var written: Int
    public var searched: Int
    public var added: Int
    public var removed: Int
    public var incomplete: Bool

    public var id: String { path }
}

/// One command the agent ran.
public struct CommandExecution: Codable, Hashable, Sendable, Identifiable {
    public var title: String?
    public var status: String?
    public var command: String?
    public var durationMs: Int64?
    public var incomplete: Bool
    public var at: Int64

    public var id: String { "\(at)-\(command ?? title ?? "")" }
}

/// One row of a bot's family: its chat, or one of its threads.
public struct FamilyRow: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var kind: String
    public var name: String?
    public var status: String?
    public var context: ContextOccupancy?
}

/// What a Context sheet shows, from `sessionContext`.
public struct SessionContext: Codable, Hashable, Sendable {
    public var occupancy: ContextOccupancy?
    public var lastTurn: TurnUsage?
    public var sessionHitRate: Double?
    public var ttl: CacheTtlHead?
    public var compactions: Int?
    public var snapshotBytes: Int64?
    public var rebasePending: Bool
    public var cache: String
    public var series: [OccupancyPoint]
    public var events: [ContextEvent]
    public var files: [FileActivity]
    public var commands: [CommandExecution]
    public var family: [FamilyRow]

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        occupancy = try? c.decodeIfPresent(ContextOccupancy.self, forKey: .occupancy)
        lastTurn = try? c.decodeIfPresent(TurnUsage.self, forKey: .lastTurn)
        sessionHitRate = try c.decodeIfPresent(Double.self, forKey: .sessionHitRate)
        ttl = try? c.decodeIfPresent(CacheTtlHead.self, forKey: .ttl)
        compactions = try c.decodeIfPresent(Int.self, forKey: .compactions)
        snapshotBytes = try c.decodeIfPresent(Int64.self, forKey: .snapshotBytes)
        rebasePending = try c.decodeIfPresent(Bool.self, forKey: .rebasePending) ?? false
        cache = try c.decodeIfPresent(String.self, forKey: .cache) ?? "none"
        series = (try? c.decodeIfPresent([OccupancyPoint].self, forKey: .series)) ?? []
        events = (try? c.decodeIfPresent([ContextEvent].self, forKey: .events)) ?? []
        files = (try? c.decodeIfPresent([FileActivity].self, forKey: .files)) ?? []
        commands = (try? c.decodeIfPresent([CommandExecution].self, forKey: .commands)) ?? []
        family = (try? c.decodeIfPresent([FamilyRow].self, forKey: .family)) ?? []
    }
}

/// One day's tokens of a range.
public struct UsageInsightDay: Codable, Hashable, Sendable, Identifiable {
    public var day: Int64
    public var turns: Int
    public var cachedReadTokens: Int64
    public var cachedWriteTokens: Int64
    public var inputTokens: Int64
    public var outputTokens: Int64
    public var billedInput: Int64

    public var id: Int64 { day }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        day = try c.decodeIfPresent(Int64.self, forKey: .day) ?? 0
        turns = try c.decodeIfPresent(Int.self, forKey: .turns) ?? 0
        cachedReadTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedReadTokens) ?? 0
        cachedWriteTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedWriteTokens) ?? 0
        inputTokens = try c.decodeIfPresent(Int64.self, forKey: .inputTokens) ?? 0
        outputTokens = try c.decodeIfPresent(Int64.self, forKey: .outputTokens) ?? 0
        billedInput = try c.decodeIfPresent(Int64.self, forKey: .billedInput)
            ?? (cachedReadTokens + cachedWriteTokens + inputTokens)
    }
}

/// Tokens and cache of a range, from `usageInsight`.
public struct UsageInsight: Codable, Hashable, Sendable {
    public var days: Int
    public var turns: Int
    public var knownTurns: Int
    public var cachedReadTokens: Int64
    public var cachedWriteTokens: Int64
    public var inputTokens: Int64
    public var outputTokens: Int64
    public var billedInput: Int64
    public var hitRate: Double?
    public var byDay: [UsageInsightDay]

    /// Billed input in a few characters: `176k`.
    public var billedLine: String { compactCount(billedInput) }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        days = try c.decodeIfPresent(Int.self, forKey: .days) ?? 7
        turns = try c.decodeIfPresent(Int.self, forKey: .turns) ?? 0
        knownTurns = try c.decodeIfPresent(Int.self, forKey: .knownTurns) ?? 0
        cachedReadTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedReadTokens) ?? 0
        cachedWriteTokens = try c.decodeIfPresent(Int64.self, forKey: .cachedWriteTokens) ?? 0
        inputTokens = try c.decodeIfPresent(Int64.self, forKey: .inputTokens) ?? 0
        outputTokens = try c.decodeIfPresent(Int64.self, forKey: .outputTokens) ?? 0
        billedInput = try c.decodeIfPresent(Int64.self, forKey: .billedInput) ?? 0
        hitRate = try c.decodeIfPresent(Double.self, forKey: .hitRate)
        byDay = (try? c.decodeIfPresent([UsageInsightDay].self, forKey: .byDay)) ?? []
    }
}
