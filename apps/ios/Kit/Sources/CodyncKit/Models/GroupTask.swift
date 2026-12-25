import Foundation

/// A member's line in a group chat about a task it started there (`add_task` in its chat there): the host's
/// `data.groupTask` on that member's message, which says the task started or, when the member said nothing of its
/// report, how it ended. The message's `text` is the
/// English line an older app shows; this app words it from `status` and opens the member's thread (`bot`, `task`).
/// Anything that doesn't read leaves the message as its text.
public struct GroupTask: Codable, Hashable, Sendable {
    /// What the line says of the task.
    public enum Status: String, Codable, Sendable {
        case started, done, failed, stopped

        /// The line's template: a phrase to look up, then filled with the title.
        public var template: String {
            switch self {
            case .started: "Started: {title}"
            case .done: "Finished: {title}"
            case .failed: "Couldn't finish: {title}"
            case .stopped: "Stopped: {title}"
            }
        }
    }

    /// The member bot whose box holds the task, and the task's id there.
    public var bot: String
    public var task: String
    public var title: String
    /// Nil for one this app doesn't know (a newer host's).
    public var status: Status?
    /// The first line of what the task reported, or the computer's words for why it didn't finish, once it ended.
    public var summary: String?

    public init(bot: String, task: String, title: String, status: Status?, summary: String? = nil) {
        self.bot = bot
        self.task = task
        self.title = title
        self.status = status
        self.summary = summary
    }

    /// Never fails its message: a field that doesn't read is empty.
    public init(from decoder: Decoder) throws {
        let c = try? decoder.container(keyedBy: CodingKeys.self)
        bot = (try? c?.decodeIfPresent(String.self, forKey: .bot)) ?? ""
        task = (try? c?.decodeIfPresent(String.self, forKey: .task)) ?? ""
        title = (try? c?.decodeIfPresent(String.self, forKey: .title)) ?? ""
        status = (try? c?.decodeIfPresent(Status.self, forKey: .status)) ?? nil
        summary = (try? c?.decodeIfPresent(String.self, forKey: .summary)).flatMap { $0?.isEmpty == false ? $0 : nil }
    }

    /// What a tap on the line opens.
    public enum Target: Equatable, Sendable {
        /// The member's thread on the task, while the task is in its box.
        case thread(WorkTask)
        /// The member's chat, once the task left its box.
        case chat
    }

    /// What a tap on the line opens, from the task as the member's work has it (`found`) and whether the member is
    /// still there: nothing once it isn't.
    public static func target(found: WorkTask?, memberKnown: Bool) -> Target? {
        if let found { return .thread(found) }
        return memberKnown ? .chat : nil
    }

    /// The bubble's lines: how the task stands (the template translated first, then the title, which is content), and
    /// the summary under it, content too when the task finished. Nil when it doesn't read as a task of a member's, which
    /// then shows as its message's text.
    public func lines(_ tr: (String) -> String = { L10n.tr($0) }) -> (head: String, summary: String?)? {
        guard let status, !bot.isEmpty, !task.isEmpty else { return nil }
        return (L10n.fill(tr(status.template), ["title": title]), status == .done ? summary : summary.map(tr))
    }
}
