// Hosts before 2.66.0: goes when VersionMismatch.minHost reaches 2.66.0, with `ConversationLink.init(from:)`.

/// What such a host's capsule says, in the words of today (`ConversationLink`): how its message stands comes as `status`,
/// and that it is work as its `lead`. Read by shape, so a copy the app kept from before the update reads the same; both
/// are nil for a capsule of today.
struct OldHostLink {
    private(set) var state: RoundState?
    private(set) var work: Bool?

    private enum CodingKeys: String, CodingKey { case status, lead }

    init(from decoder: Decoder) {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self),
              let status = try? c.decodeIfPresent(String.self, forKey: .status) else { return }
        let handedOut = (try? c.decodeIfPresent(String.self, forKey: .lead)) == "handedOut"
        work = handedOut ? true : nil
        state = switch status {
        case "queued", "sent": .waiting
        case "completed": handedOut ? .done : .answered
        case "failed": .failed
        case "cancelled": .stopped
        default: nil
        }
    }
}
