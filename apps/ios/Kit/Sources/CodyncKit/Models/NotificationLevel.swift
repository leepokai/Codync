/// How much a computer (or one bot) notifies; the host filters by it. `off` is only ever a device's: a bot's own
/// off is its Notifications switch.
public enum NotificationLevel: String, Codable, CaseIterable, Sendable {
    case off, all, important, needed

    /// The levels a bot may be set to, over each device's own.
    public static let botLevels: [Self] = [.all, .important, .needed]

    /// A level this app doesn't know reads as `all`, so it never loses the computers or bots it is saved with.
    public init(from decoder: any Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .all
    }

    /// Whether an on/off switch can say it: the row a computer without levels gets.
    public var fitsSwitch: Bool { self == .off || self == .all }

    public var label: String {
        switch self {
        case .off: "Off"
        case .all: "All"
        case .important: "Important"
        case .needed: "Only when needed"
        }
    }

    /// The line under the choice in the menu.
    public var detail: String {
        switch self {
        case .off: "Nothing from this computer"
        case .all: "Every reply and report"
        case .important: "Results you're waiting for, and what needs you"
        case .needed: "Only questions, approvals and errors"
        }
    }

    /// The sentence under a computer's row.
    public var summary: String {
        switch self {
        case .off, .all: detail
        case .important: "Results you're waiting for and what needs you make a sound. The rest arrives silently."
        case .needed: "Only questions, approvals and errors make a sound. The rest arrives silently."
        }
    }
}
