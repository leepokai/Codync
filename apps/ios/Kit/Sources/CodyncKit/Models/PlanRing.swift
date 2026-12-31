import Foundation

/// How much of its plan the account a thread runs on has used, in the one window its ⋯ names (`work[].plan`, the ring in
/// the desktop's header). The host picks the window (`usage::ring`): the week, unless another window that holds the
/// thread back is past the host's fixed 75% (`HEADROOM_PERCENT`) and fuller, which is what stops the thread first.
public struct PlanRing: Codable, Hashable, Sendable {
    /// How close a plan's window is to its limit, which its color follows.
    public enum Level: Hashable, Sendable {
        /// Room left: ink.
        case low
        /// Past `headroom`: amber.
        case near
        /// Used up: coral.
        case exhausted

        /// The host's fixed `HEADROOM_PERCENT`, where background work waits.
        public static let headroom = 75.0

        /// A plan window's level by how much of it is used.
        public init(percent: Double) {
            self = percent >= 100 ? .exhausted : percent > Self.headroom ? .near : .low
        }
    }

    /// The window's name as the host has it ("Weekly", "5-hour").
    public var label: String
    /// Whole percent used, 0 to 100.
    public var percent: Int
    /// The agent's checks fail since this reading: the Usage tab's "Out of date".
    public var outOfDate: Bool

    public init(label: String, percent: Int, outOfDate: Bool = false) {
        self.label = label
        self.percent = percent
        self.outOfDate = outOfDate
    }

    private enum CodingKeys: String, CodingKey { case label, percent, outOfDate }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        label = try c.decode(String.self, forKey: .label)
        percent = min(100, max(0, try c.decode(Int.self, forKey: .percent)))
        outOfDate = (try c.decodeIfPresent(Bool.self, forKey: .outOfDate)) ?? false
    }

    /// "Weekly · 42% used", the window named as the Usage tab names it ("Session" for the 5-hour one), then "Out of date"
    /// where it is.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        [tr(UsageWindow.title(ofLabel: label)), L10n.fill(tr("{percent}% used"), ["percent": String(percent)]),
         outOfDate ? tr("Out of date") : nil].compactMap(\.self).joined(separator: " · ")
    }
}
