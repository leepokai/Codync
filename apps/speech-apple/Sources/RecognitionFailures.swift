import Foundation

/// Recognitions that stop right after they start: `limit` in a row means starting again won't help.
struct RecognitionFailures {
    private static let quick: TimeInterval = 2
    private static let limit = 3
    private var quickInARow = 0

    /// A recognition stopped by itself `elapsed` seconds in; true once it's broken.
    mutating func stopped(after elapsed: TimeInterval) -> Bool {
        quickInARow = elapsed < Self.quick ? quickInARow + 1 : 0
        return quickInARow >= Self.limit
    }

    /// Words came through: the recognizer works.
    mutating func reset() { quickInARow = 0 }
}
