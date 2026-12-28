import Foundation

/// A thread's model panel footer: its permissions (a mode id), Fast mode and compaction, as `setThreadOptions` sends
/// them; a key left nil isn't sent and stays. With its bot's Thread settings off the change is the thread's own, on it
/// goes to Thread settings; the chat never changes. `follow` drops what the thread keeps of its own.
public struct ThreadOptions: Codable, Hashable, Sendable {
    public var mode: String?
    public var fastMode: Bool?
    public var compaction: CompactionThreshold?
    public var follow: Bool?

    public init(mode: String? = nil, fastMode: Bool? = nil, compaction: CompactionThreshold? = nil, follow: Bool? = nil) {
        self.mode = mode
        self.fastMode = fastMode
        self.compaction = compaction
        self.follow = follow
    }

    /// As `task`'s thread works now, or will from its next turn.
    public init(_ task: WorkTask) {
        self.init(mode: task.permissions?.picked, fastMode: task.fastMode, compaction: task.compaction)
    }

    /// Back to its bot's threads' settings.
    public static let followBot = ThreadOptions(follow: true)

    /// Only what differs from `base`, the keys to send; nil when nothing does.
    public func changes(from base: ThreadOptions) -> ThreadOptions? {
        let changed = ThreadOptions(mode: mode == base.mode ? nil : mode, fastMode: fastMode == base.fastMode ? nil : fastMode,
                                    compaction: compaction == base.compaction ? nil : compaction)
        return changed == ThreadOptions() ? nil : changed
    }
}
