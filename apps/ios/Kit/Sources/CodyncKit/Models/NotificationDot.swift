import Foundation

/// The one mark every list shows for what is new ([notification dots](docs/design/notification-dots.md)), the host's
/// `dot`: never a count, and only one at a time, amber over red over white.
public enum NotificationDot: String, Codable, CaseIterable, Comparable, Sendable {
    /// A card (a permission, a question, a sign-in) waits on the user: it goes only once answered.
    case needsYou
    /// A thread the user started failed or was stopped, and they haven't looked since: it goes once opened.
    case failed
    /// A new reply, or a thread the user started finished, not yet seen: it goes once opened.
    case unread

    /// The one that wins over the others is the greatest: `max()` of several is the one to show.
    private var weight: Int {
        switch self {
        case .needsYou: 3
        case .failed: 2
        case .unread: 1
        }
    }

    public static func < (a: Self, b: Self) -> Bool { a.weight < b.weight }

    /// What VoiceOver says for it: a phrase to look up.
    public var label: String {
        switch self {
        case .needsYou: "Needs you"
        case .failed: "Failed"
        case .unread: "Unread"
        }
    }

    /// It goes once the user opens what it is on (white and red); amber waits for an answer.
    public var clearsOnOpen: Bool { self != .needsYou }

    /// What UI tests find it by (`dot-unread`).
    public var accessibilityID: String { "dot-\(rawValue)" }

    /// A bot's chat from a host before dots, as the host works it out: amber while a card waits, else white while a
    /// message is unread.
    public static func ofChat(unread: Int, waiting: Int) -> Self? {
        if waiting > 0 { return .needsYou }
        return unread > waiting ? .unread : nil
    }
}

public extension Sequence {
    /// The dot that shows for several things (a tab, a folded heading): the highest of theirs, nil when all is seen.
    func highestDot(_ dot: (Element) -> NotificationDot?) -> NotificationDot? {
        compactMap(dot).max()
    }
}
