import Foundation

public extension Entry {
    /// A message of the user's waiting behind the bot's work: the computer hasn't given it to the agent yet.
    var isQueued: Bool { kind == "user" && data.status == "queued" }

    /// Whether the views list it: not a message taken back (`unqueue`) or a capsule that moved, nor an option pressed on a choice card that the
    /// agent hasn't read yet, which only its card shows (`answerWaits`).
    var isShown: Bool { data.removed != true && !(isQueued && data.from == "decision") }
}

public extension Array where Element == Entry {
    /// While the bot works, the user's waiting messages show above the composer instead of in the chat (sent now
    /// with `steer`, taken back with `unqueue`), oldest first. A bot that isn't working starts them at once. One for a group
    /// on another computer shows there whatever the bots do, until that computer has it.
    func queue(working: Bool) -> [Entry] {
        filter { (working && $0.isQueued) || $0.isUndelivered }.sorted { $0.seq < $1.seq }
    }

    /// The chat without the messages `queue(working:)` shows above the composer.
    func hidingQueue(working: Bool) -> [Entry] {
        filter { !(working && $0.isQueued) && !$0.isUndelivered }
    }
}
