import CodyncKit

/// The status group each bot stands in while its list is open, kept with its row's place (`HeldRows`): a heading counts the
/// rows under it and a move goes among them, whatever a bot's status became meanwhile.
public struct HeldStatuses {
    private var groups: [BotReference: StatusGroup] = [:]

    public init() {}

    /// From here on `items` stand in the groups they are in now, or were held in before.
    public mutating func hold(_ items: [RosterItem]) {
        for item in items where groups[item.ref] == nil && !item.bot.pinned && item.bot.section == nil {
            groups[item.ref] = item.bot.statusGroup
        }
    }

    /// From here on each stands in the group of its status.
    public mutating func release() { groups = [:] }

    public func group(of item: RosterItem) -> StatusGroup { groups[item.ref] ?? item.bot.statusGroup }
}
