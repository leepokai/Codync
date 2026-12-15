import Foundation

/// An ended thread older than its bot's `work` carries (`olderThreads`): a `work` row and the bot whose box it is in.
public struct OlderThread: Codable, Hashable, Sendable {
    public var botId: String
    public var task: WorkTask

    private enum CodingKeys: String, CodingKey { case botId }

    public init(botId: String, task: WorkTask) {
        self.botId = botId
        self.task = task
    }

    public init(from decoder: Decoder) throws {
        botId = try decoder.container(keyedBy: CodingKeys.self).decode(String.self, forKey: .botId)
        task = try WorkTask(from: decoder)
    }

    /// As the host sends it: the `work` row with `botId` beside its fields (the phone's mirror keeps it so).
    public func encode(to encoder: Encoder) throws {
        try task.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(botId, forKey: .botId)
    }
}

/// One page of `olderThreads`, newest first, each row that doesn't read left out.
public struct OlderThreadsPage: Decodable, Sendable {
    public var threads: [OlderThread]
    public var more: Bool

    private enum CodingKeys: String, CodingKey { case threads, more }

    private struct Slot: Decodable {
        var row: OlderThread?
        init(from decoder: Decoder) throws { row = try? OlderThread(from: decoder) }
    }

    public init(threads: [OlderThread], more: Bool) {
        self.threads = threads
        self.more = more
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        threads = try c.decode([Slot].self, forKey: .threads).compactMap(\.row)
        more = try c.decode(Bool.self, forKey: .more)
    }
}

/// A computer's older threads as far as the Threads list has paged them.
public struct OlderThreadList: Equatable, Sendable {
    /// The pages the host sent; the next asks before the oldest of them.
    public private(set) var rows: [OlderThread] = []
    /// Ended threads that left their bot's `work` (past its last day) while connected, as they last read.
    public private(set) var kept: [OlderThread] = []
    private var refreshed: [OlderThread] = []
    /// Another page may follow.
    public private(set) var more = true
    /// Threads dropped here: their bot's next `work` without them doesn't keep them.
    private var dropped: Set<String> = []
    /// Listed as last read (the mirror's copy, or before a reconnect): still shown, so the list keeps its order, until
    /// the first page asked again replaces them.
    public private(set) var stale = false

    public init() {}

    /// The rows the phone's mirror kept (`shown`), shown until the first page replaces them.
    public init(cached: [OlderThread]) {
        rows = cached
        stale = true
    }

    /// Every row listed, a kept one over its paged row, as the mirror saves them.
    public var shown: [OlderThread] {
        let kept = Set(kept.map { "\($0.botId)/\($0.task.id)" })
        return self.kept + rows.filter { !kept.contains("\($0.botId)/\($0.task.id)") }
    }

    /// Whether the Threads list should ask for the first page: none yet, or only the stale ones.
    public var wantsFirstPage: Bool { stale || rows.isEmpty }

    /// Where the next page starts: the oldest `endedAt` held, nil for the first page (stale rows count for none).
    public var cursor: Int64? { stale ? nil : rows.compactMap(\.task.endedAt).min() }

    /// What was read may be stale (a new `hello`, another keep choice): it stays listed until the first page comes.
    /// The rows kept from `work` so far join the stale ones; one kept from here on stays over the first page.
    public mutating func restart() {
        rows = shown
        kept = []
        refreshed = []
        stale = true
        more = true
    }

    /// A page that doesn't reach further back ends the paging, so a host that repeats itself never loops. The first
    /// page after `restart` replaces the stale rows.
    public mutating func add(_ page: OlderThreadsPage) {
        if stale {
            stale = false
            rows = []
        }
        let before = cursor
        // A thread dropped meanwhile (the page may have been asked before the drop reached the computer) stays out.
        rows += page.threads.filter { !dropped.contains("\($0.botId)/\($0.task.id)") }
        more = page.more && cursor != nil && cursor != before
    }

    /// `botId`'s `work` went from `was` to `now`: an ended thread it no longer carries stays listed, as it last read.
    public mutating func keep(_ botId: String, was: [WorkTask], now: [WorkTask]) {
        let carried = Set(now.map(\.id))
        for task in was where task.endedAt != nil && !carried.contains(task.id) && !dropped.contains("\(botId)/\(task.id)") {
            kept.removeAll { $0.botId == botId && $0.task.id == task.id }
            kept.append(OlderThread(botId: botId, task: task))
        }
    }

    /// A thread dropped (`dropWork`): out of the list, and not kept once it leaves its bot's `work`.
    public mutating func remove(_ taskId: String, of botId: String) {
        dropped.insert("\(botId)/\(taskId)")
        rows.removeAll { $0.botId == botId && $0.task.id == taskId }
        kept.removeAll { $0.botId == botId && $0.task.id == taskId }
        refreshed.removeAll { $0.botId == botId && $0.task.id == taskId }
    }

    /// `taskId` of `botId` renamed `title` (`renameWork`): an older thread left its bot's `work`, so no sync brings it.
    /// It reads as the computer saved it, on one line with single spaces.
    public mutating func retitle(_ taskId: String, of botId: String, to title: String) {
        let title = title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        for i in rows.indices where rows[i].botId == botId && rows[i].task.id == taskId { rows[i].task.title = title }
        for i in kept.indices where kept[i].botId == botId && kept[i].task.id == taskId { kept[i].task.title = title }
        for i in refreshed.indices where refreshed[i].botId == botId && refreshed[i].task.id == taskId { refreshed[i].task.title = title }
    }

    public func task(_ taskId: String, of botId: String) -> WorkTask? {
        currentTask(taskId, of: botId) ?? rows.first { $0.botId == botId && $0.task.id == taskId }?.task
    }

    public func currentTask(_ taskId: String, of botId: String) -> WorkTask? {
        let current = stale ? refreshed : kept + refreshed + rows
        return current.first { $0.botId == botId && $0.task.id == taskId }?.task
    }

    /// A lookup for an open chat doesn't move the archive's paging cursor or join its list.
    public mutating func rememberRefreshed(_ row: OlderThread) {
        guard !dropped.contains("\(row.botId)/\(row.task.id)") else { return }
        refreshed.removeAll { $0.botId == row.botId && $0.task.id == row.task.id }
        refreshed.append(row)
    }

    /// `botId`'s older threads by bot, for `WorkTask.merging`: a kept one first, over its paged row.
    public var byBot: [String: [WorkTask]] { Dictionary(grouping: kept + rows, by: \.botId).mapValues { $0.map(\.task) } }
}

public extension WorkTask {
    /// A bot's `work`, then its older threads, each task once: the bot's own copy wins.
    static func merging(_ work: [WorkTask], older: [WorkTask]) -> [WorkTask] {
        var seen = Set<String>()
        return (work + older).filter { seen.insert($0.id).inserted }
    }
}
