import Foundation

/// Who a new thread is with, where it works and what it runs on, as its page has them. The next one starts from what this one had,
/// kept on this device for each account. What is nil is the bot's to say: its default folder, its worktree mode, its threads' model.
public struct NewThreadChoice: Codable, Hashable, Sendable {
    public var computerId: ComputerID
    /// Nil: no bot.
    public var botId: String?
    /// The folder, a full path; nil for the default (the bot's first project, or a folder of its own).
    public var cwd: String?
    /// With a bot, a folder on another computer in place of one here.
    public var remote: RemoteFolder?
    public var place: ThreadPlace?
    /// The model picked: with a bot, on the agent and login its threads started on then; without one, with its agent and login.
    public var model: ThreadPick?
    /// Without a bot, the mode it works in once a `model` was picked; nil: the agent's Auto mode.
    public var approval: ThreadSetup.Approval?

    public init(computerId: ComputerID, botId: String? = nil, cwd: String? = nil, remote: RemoteFolder? = nil, place: ThreadPlace? = nil,
                model: ThreadPick? = nil, approval: ThreadSetup.Approval? = nil) {
        self.computerId = computerId
        self.botId = botId
        self.cwd = cwd
        self.remote = remote
        self.place = place
        self.model = model
        self.approval = approval
    }

    /// What the page opens with: `last`'s while its bot, or without one its computer, is among those that can start a thread;
    /// else no bot on the first computer that can, else the `lead` bot, else the first.
    public static func first(last: NewThreadChoice?, bots: [BotReference], lead: BotReference?, plains: [ComputerID]) -> NewThreadChoice? {
        if let last, last.botId == nil ? plains.contains(last.computerId) : bots.contains(where: last.isWith) { return last }
        if let plain = plains.first { return NewThreadChoice(computerId: plain) }
        return (lead ?? bots.first).map { NewThreadChoice(computerId: $0.computerId, botId: $0.botId) }
    }

    public func isWith(_ bot: BotReference) -> Bool { bot.computerId == computerId && bot.botId == botId }

    /// What the next one starts from: without a bot the computer keeps what it ran on (`lastPlainThread`).
    public var forNext: NewThreadChoice {
        var next = self
        if botId == nil { (next.model, next.approval) = (nil, nil) }
        return next
    }
}

/// A new thread without a bot, as its page has it. `last`: what the last one on that computer ran on (`lastPlainThread`).
public extension NewThreadChoice {
    /// What it runs on: what was picked, else what the last one did, else `first`.
    func plainPick(last: ThreadSetup?, first: ThreadPick) -> ThreadPick { model ?? last.flatMap(ThreadPick.init(last:)) ?? first }

    /// Its mode, which goes with the agent; nil: that one's Auto mode.
    func plainApproval(last: ThreadSetup?) -> ThreadSetup.Approval? {
        model == nil ? last.flatMap { ThreadPick(last: $0) == nil ? nil : $0.approval } : approval
    }

    func choosing(_ pick: ThreadPick, approval: ThreadSetup.Approval?) -> NewThreadChoice {
        var next = self
        (next.model, next.approval) = (pick, approval)
        return next
    }
}

/// A new thread with this bot, as its page has it.
public extension Bot {
    /// The folder it works in when none is picked: the bot's default project, else its own.
    var threadFolder: String { projects?.first ?? cwd }

    /// Whether it may name its place: in a git project of the bot, or in a folder on another computer, which makes the worktree there.
    func offersPlace(for choice: NewThreadChoice) -> Bool { choice.remote != nil || isGitProject(choice.cwd ?? threadFolder) }

    /// The place `choice` stands for: the one picked, else the bot's worktree mode's. Nil for side by side: a worktree only
    /// once another thread works there.
    func place(for choice: NewThreadChoice) -> ThreadPlace? {
        if let place = choice.place { return place }
        if choice.remote != nil { return .here }
        return switch worktreeMode {
        case .always: .worktree
        case .off: .here
        case .sideBySide, nil: nil
        }
    }

    /// What it runs on: the model picked, while the bot's threads start on the agent and login it was picked on, else theirs.
    func pick(for choice: NewThreadChoice) -> ThreadPick {
        let own = ThreadPick(login: threadsAgent.login, model: ThreadSetup.Model(of: threadsAgent))
        return choice.model.flatMap { $0.login == own.login ? $0 : nil } ?? own
    }

    /// `choice` with `model` picked; the one the bot's threads start on is none, and stays the bot's to say.
    func choosing(_ model: ThreadSetup.Model, in choice: NewThreadChoice) -> NewThreadChoice {
        var next = choice
        next.model = nil
        let own = pick(for: next)
        if model != own.model { next.model = ThreadPick(login: own.login, model: model) }
        return next
    }

    /// What it sends in place of the bot's setup; its place only to a computer that `takesPlace`, where one is offered.
    func setup(for choice: NewThreadChoice, takesPlace: Bool) -> ThreadSetup? {
        let model = pick(for: choice).model
        return .withBot(cwd: choice.cwd, model: model == ThreadSetup.Model(of: threadsAgent) ? nil : model, remote: choice.remote,
                        place: takesPlace && offersPlace(for: choice) ? choice.place : nil)
    }
}
