import Foundation

/// Where a thread is: in a bot's box, or a computer's box without a bot. Named by its task, or by the thread itself where a
/// notification knows no more.
public struct ThreadReference: Codable, Hashable, Sendable {
    public enum Name: Codable, Hashable, Sendable {
        case task(String), thread(String)

        public var isTask: Bool { if case .task = self { true } else { false } }
    }

    public var computerId: ComputerID
    public var botId: String
    public var name: Name

    public init(computerId: ComputerID, botId: String, name: Name) {
        self.computerId = computerId
        self.botId = botId
        self.name = name
    }

    /// Whether `task`, of its bot, is the one it names.
    public func names(_ task: WorkTask) -> Bool {
        switch name {
        case let .task(id): task.id == id
        case let .thread(id): task.thread == id
        }
    }
}
