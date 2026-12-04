import Foundation

/// Automatic task handoffs without a user message, independent of concurrent threads.
/// An optional missing value means an older host; an explicit null means unlimited.
public enum TaskHopLimit: Codable, Hashable, Sendable {
    case count(Int)
    case unlimited

    public init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { self = .unlimited; return }
        let count = try value.decode(Int.self)
        guard (1...Int(UInt32.max)).contains(count) else {
            throw DecodingError.dataCorruptedError(in: value, debugDescription: "A task handoff limit is a positive 32-bit integer or null")
        }
        self = .count(count)
    }

    public func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .count(let count): try value.encode(count)
        case .unlimited: try value.encodeNil()
        }
    }
}
