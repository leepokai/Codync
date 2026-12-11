import Foundation

/// How much of its plan the account a thread runs on has used, in the window its header ring shows (`work[].plan`).
/// The host picks the window (`usage::ring`): the week, unless another window that holds the thread back is past the
/// host's fixed 75% (`HEADROOM_PERCENT`) and fuller, which is what stops the thread first.
public struct PlanRing: Codable, Hashable, Sendable {
    /// How close the window is to its limit, which the ring's color follows.
    public enum Level: String, Codable, Hashable, Sendable {
        /// Room left: ink.
        case low
        /// Past `headroom`: amber.
        case near
        /// Used up: coral.
        case exhausted

        /// The host's fixed `HEADROOM_PERCENT`, where background work waits.
        public static let headroom = 75.0

        /// A plan window's level by how much of it is used, as the host says the ring's.
        public init(percent: Double) {
            self = percent >= 100 ? .exhausted : percent > Self.headroom ? .near : .low
        }
    }

    /// The window's id (`seven_day`, `five_hour`…) and its name as the Usage tab shows it ("Weekly").
    public var id: String
    public var label: String
    /// Whole percent used, 0 to 100.
    public var percent: Int
    public var level: Level
    public var resetsAt: Int64?
    /// The agent's checks fail since this reading: the Usage tab's "Out of date".
    public var outOfDate: Bool

    public init(id: String, label: String, percent: Int, level: Level, resetsAt: Int64? = nil, outOfDate: Bool = false) {
        self.id = id
        self.label = label
        self.percent = percent
        self.level = level
        self.resetsAt = resetsAt
        self.outOfDate = outOfDate
    }

    private enum CodingKeys: String, CodingKey { case id, label, percent, level, resetsAt, outOfDate }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decode(String.self, forKey: .label)
        percent = min(100, max(0, try c.decode(Int.self, forKey: .percent)))
        level = try c.decode(Level.self, forKey: .level)
        resetsAt = try c.decodeIfPresent(Int64.self, forKey: .resetsAt)
        outOfDate = (try c.decodeIfPresent(Bool.self, forKey: .outOfDate)) ?? false
    }

    /// Whole percent remaining, 0 to 100 (wire `percent` stays used%).
    public var remainingPercent: Int {
        min(100, max(0, 100 - percent))
    }

    /// What it says out loud: "Weekly · 58% left", the window named as the Usage tab names it ("Session" for the
    /// 5-hour one).
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        "\(tr(UsageWindow.title(ofLabel: label))) · \(L10n.fill(tr("{percent}% left"), ["percent": String(remainingPercent)]))"
    }
}
