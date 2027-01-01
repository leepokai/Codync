/// Only the fields the bot widgets and control render, including work outside the chat.
public struct WidgetBotState: Equatable, Sendable {
    public let computerId: ComputerID
    public let id: String
    public let status: String
    private let name: String
    private let shape: String
    private let color: String
    private let icon: CustomIcon?
    private let line: String
    private let lastAt: Int64

    public init(_ bot: Bot, computerId: ComputerID) {
        self.computerId = computerId
        id = bot.id
        name = bot.name
        shape = bot.avatarShape
        color = bot.avatarColor
        icon = bot.customIcon
        status = bot.outsideStatus
        line = bot.isBusyOutside ? bot.outsideLine() : ""
        lastAt = bot.lastAt
    }

    public func recoversOutsideChange(_ bot: Bot, computerId: ComputerID) -> Bool {
        id == bot.id && self.computerId == computerId && status != bot.outsideStatus && bot.outsideStatus != bot.status
    }
}
