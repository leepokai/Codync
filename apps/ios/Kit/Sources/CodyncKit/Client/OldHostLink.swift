// Hosts before 2.66.0: goes when VersionMismatch.minHost reaches 2.66.0, with `ConversationLink.init(from:)`.

/// How the talk a capsule of such a host leads to stands (`ConversationLink.state`): it says how its message does, as
/// `status`. Read by shape, so a copy the app kept from before the update reads the same; nil for a capsule of today.
struct OldHostLink {
    private(set) var state: RoundState?

    private enum CodingKeys: String, CodingKey { case status }

    init(from decoder: Decoder) {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self),
              let status = try? c.decodeIfPresent(String.self, forKey: .status) else { return }
        state = switch status {
        case "queued", "sent": .waiting
        case "completed": .answered
        case "failed": .failed
        case "cancelled": .stopped
        default: nil
        }
    }
}
