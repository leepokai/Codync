/// What came of choosing a new group chat's computer, where there are several (`group_placed`).
public enum GroupPlacement: Hashable, Sendable {
    /// What keeps bots from sharing a group, or the group from being made.
    public enum Barrier: String, Sendable { case update, apart, account, kept, offline }

    /// `chosen`: the user picked the computer, not the form.
    case made(chosen: Bool), failed(chosen: Bool)
    case blocked(Barrier)

    var properties: [String: Analytics.Value] {
        switch self {
        case let .made(chosen): ["outcome": .string("made"), "chosen": .bool(chosen)]
        case let .failed(chosen): ["outcome": .string("failed"), "chosen": .bool(chosen)]
        case let .blocked(why): ["outcome": .string("blocked"), "why": .string(why.rawValue)]
        }
    }
}
