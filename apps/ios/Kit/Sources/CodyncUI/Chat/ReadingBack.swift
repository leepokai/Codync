import CoreGraphics

/// Whether the reader goes back through a conversation, for what stands at its end to give way: once they have moved it more than a
/// little up, well away from its end, until as much down again. The end itself, where the list follows, is the list's to know.
struct ReadingBack {
    /// More than a finger that wavers.
    private static let turn: CGFloat = 26
    private static let awayFromEnd: CGFloat = 90

    private(set) var isOn: Bool
    /// Where the list was, and how far it was from its end.
    private var last: (offset: CGFloat, left: CGFloat)?
    /// How far the reader has gone since they last turned around; up is less than nothing.
    private var gone: CGFloat = 0

    init(isOn: Bool = false) { self.isOn = isOn }

    /// The reader moved the list to `offset`. `start` is where its first message rests, `end` its newest.
    mutating func move(to offset: CGFloat, start: CGFloat, end: CGFloat) {
        // Pulled past its start, the list springs back by itself, which is no way on.
        let offset = max(offset, start)
        let left = end - offset
        defer { last = (offset, left) }
        guard let last else { return }
        // A row over the screen that gets its height moves the offset, a reply that grows under it the end: neither is the reader's doing.
        let ways = [offset - last.offset, last.left - left]
        let step = abs(ways[0]) < abs(ways[1]) ? ways[0] : ways[1]
        if step * gone < 0 { gone = 0 }
        gone += step
        if gone < -Self.turn, left > Self.awayFromEnd {
            isOn = true
        } else if gone > Self.turn {
            isOn = false
        }
    }
}
