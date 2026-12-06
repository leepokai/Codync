import Foundation

/// A bot's group reply thread at work (`bot.replyThreads`): it answers in `group`, takes none of the bot's seats and
/// has no task. The bot's details list it under Threads, after the threads in its seats, as a row outside the limit that
/// opens the group's chat.
public struct ReplyThread: Codable, Identifiable, Hashable, Sendable {
    public enum Status: String, Codable, Sendable {
        case working, needsYou

        /// The mark its row shows, a task's.
        public var mark: WorkTask.Status { self == .needsYou ? .needsYou : .working }
    }

    /// The group bot it replies in.
    public var group: String
    public var status: Status
    /// What it does now, in a few words; empty when the host has nothing to say.
    public var activity: String
    /// When it started, in ms; nil when the host doesn't say.
    public var startedAt: Int64?

    public var id: String { group }

    public init(group: String, status: Status, activity: String = "", startedAt: Int64? = nil) {
        self.group = group
        self.status = status
        self.activity = activity
        self.startedAt = startedAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        group = try c.decode(String.self, forKey: .group)
        status = try c.decode(Status.self, forKey: .status)
        activity = try c.decodeIfPresent(String.self, forKey: .activity) ?? ""
        startedAt = try c.decodeIfPresent(Int64.self, forKey: .startedAt)
    }

    /// Its row's line: Needs you, else what it does, else that it replies.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        if status == .needsYou { return tr("Needs you") }
        return activity.isEmpty ? tr("Replying in the group") : tr(activity)
    }
}

/// A bot's `replyThreads` as the host sent them, each one that doesn't read (a status a newer host adds) left out.
struct ReplyThreadList: Decodable {
    var threads: [ReplyThread]

    init(from decoder: Decoder) throws {
        threads = try decoder.singleValueContainer().decode([Lenient<ReplyThread>].self).compactMap(\.value)
    }
}
