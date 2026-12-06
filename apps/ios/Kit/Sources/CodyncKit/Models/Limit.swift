import Foundation

/// A brake on runaway work the user turns on (`limits` on a bot row, `sessionWakes` on the network): off by default,
/// holding to `at` while on (docs/features/usage-limits.md#usage-brakes).
public struct Limit: Codable, Hashable, Sendable {
    public var on: Bool
    public var at: Int

    public init(on: Bool, at: Int) {
        self.on = on
        self.at = at
    }

    /// The limits this app shows, as the host names them; each one's scale (the host's `LimitKey::scale`) and copy.
    public enum Key: String, CaseIterable, Sendable {
        case backgroundNearLimit, waitingRequests, waitingTasks, followUpChain, waitingFollowUps, routineQueue
        case createdBots, createdRoutines, watchdogWakes, approvalWait, groupRounds, groupReplies

        public var range: ClosedRange<Int> {
            switch self {
            case .backgroundNearLimit: 50...95
            case .waitingRequests, .routineQueue, .followUpChain: 4...100
            case .waitingTasks: 5...100
            case .waitingFollowUps, .groupReplies: 2...50
            case .createdBots, .createdRoutines: 5...50
            case .watchdogWakes: 15...240
            case .approvalWait: 5...240
            case .groupRounds: 1...10
            }
        }

        public var step: Int {
            switch self {
            case .backgroundNearLimit, .waitingTasks, .createdBots, .createdRoutines, .approvalWait: 5
            case .waitingRequests, .routineQueue, .followUpChain: 4
            case .waitingFollowUps, .groupReplies: 2
            case .watchdogWakes: 15
            case .groupRounds: 1
            }
        }

        public var title: String {
            switch self {
            case .backgroundNearLimit: "Hold background work near usage limit"
            case .waitingRequests: "Limit waiting requests to bots"
            case .waitingTasks: "Limit waiting tasks"
            case .followUpChain: "Limit follow-ups in a row"
            case .waitingFollowUps: "Limit waiting follow-ups"
            case .routineQueue: "Limit queued routine runs"
            case .createdBots: "Limit bots it creates"
            case .createdRoutines: "Limit routines per change"
            case .watchdogWakes: "Space out watchdog wake-ups"
            case .approvalWait: "Decline unanswered approvals"
            case .groupRounds: "Limit rounds"
            case .groupReplies: "Limit replies"
            }
        }

        public var detail: String {
            switch self {
            case .backgroundNearLimit:
                "Near the agent's usage limit, dreaming, the lead's scheduled check-ins and watchdog wake-ups wait. Off: they run at any usage."
            case .waitingRequests: "Refuse the bot's requests to other bots while this many wait to start."
            case .waitingTasks: "The bot can't add more tasks to its box while this many wait to start."
            case .followUpChain: "After this many follow-ups in a row without a word from you, the bot stops and asks you."
            case .waitingFollowUps: "The bot can't set more follow-ups while this many wait."
            case .routineQueue: "A routine of this bot's refuses new runs while this many wait to start; a webhook tries again later."
            case .createdBots: "With Manage team on, the bot can't create more bots while this many made by it or by its bots are still there."
            case .createdRoutines: "With Manage team on, one change by the bot saves at most this many routines."
            case .watchdogWakes:
                "Wake the bot for one stuck thread at most once in this long. Off: as often as the watchdog looks, every 5 minutes."
            case .approvalWait:
                "An approval card nobody answers in this long is declined, and the bot goes on without that action. Off: it waits for you."
            case .groupRounds:
                "A room turn stops after this many rounds of members answering each other. Off: it goes on until no one is asked."
            case .groupReplies: "A room turn stops after this many replies in all."
            }
        }

        /// The stepper's label.
        public var label: String {
            switch self {
            case .backgroundNearLimit: "Starts at"
            case .watchdogWakes: "Every"
            case .approvalWait: "After"
            default: "At most"
            }
        }

        /// `at` as its row shows it (untranslated template for minutes, filled by the view).
        public var unit: Unit {
            switch self {
            case .backgroundNearLimit: .percent
            case .watchdogWakes, .approvalWait: .minutes
            default: .count
            }
        }

        /// The bot editor's two groups, in order; a group's limits live in its own editor.
        public static let nearUsage: [Key] = [.backgroundNearLimit]
        public static let withoutYou: [Key] = [.waitingRequests, .waitingTasks, .followUpChain, .waitingFollowUps,
                                               .routineQueue, .createdBots, .createdRoutines, .watchdogWakes,
                                               .approvalWait]
        public static let group: [Key] = [.groupRounds, .groupReplies]
    }

    public enum Unit: Sendable { case percent, minutes, count }

    /// The computer's limit on a session's wakes by push (`sessionWakes`): its scale.
    public static let sessionWakesRange = 2...60
    public static let sessionWakesStep = 2

    /// The limits a row carries, without one that didn't read (a newer shape): nil when the row has none.
    static func decodeMap(_ raw: [String: LenientLimit]?) -> [String: Limit]? {
        raw?.compactMapValues(\.limit)
    }
}

/// A limit that reads as nil instead of failing the row when a newer host changes its shape.
struct LenientLimit: Decodable {
    let limit: Limit?
    init(from decoder: Decoder) throws { limit = try? Limit(from: decoder) }
}
