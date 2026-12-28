import Foundation

/// The encoding the host picks for a session's path and bandwidth (`answer` and `tune`, see `host/src/screen/quality.rs`).
struct Encoding {
    var maxBitrate: Int
    var maxFramerate: Int
    /// Longest side of the frames sent, in pixels; `nil` = whatever the viewer can show.
    var maxLongEdge: Double?

    init(_ p: [String: Any]) {
        maxBitrate = min(16_000_000, max(100_000, p["maxBitrateBps"] as? Int ?? 16_000_000))
        maxFramerate = min(60, max(1, p["maxFramerate"] as? Int ?? 60))
        maxLongEdge = (p["maxLongEdge"] as? Double).flatMap { $0 >= 320 ? $0 : nil }
    }
}
