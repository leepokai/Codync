import CoreGraphics

/// A finger on a row of tabs: where it has the ground, and which tab it picks as it lifts.
public struct TabTouch: Equatable, Sendable {
    /// From here on it slides and is no tap.
    private static let slop: CGFloat = 10
    /// So far above or below the row it has left it, as it would a button.
    private static let reach: CGFloat = 60

    private let count: Int
    private let place: CGSize
    public private(set) var slides = false

    public init(count: Int, place: CGSize) {
        self.count = count
        self.place = place
    }

    /// The finger is this far from where it came down. Once it slid it is no tap, also back where it began.
    public mutating func moved(by way: CGSize) {
        slides = slides || hypot(way.width, way.height) > Self.slop
    }

    /// The finger is gone: the next one starts as a tap.
    public mutating func ended() { slides = false }

    /// The middle of the ground under a finger, never past the first or the last tab's; nil where it has left the row.
    public func ground(at finger: CGPoint) -> CGFloat? {
        guard finger.y > -Self.reach, finger.y < place.height + Self.reach else { return nil }
        return min(middle(of: count - 1), max(middle(of: 0), finger.x))
    }

    public func middle(of tab: Int) -> CGFloat { place.width * (CGFloat(tab) + 0.5) }

    /// The tab whose place `x` is in.
    public func tab(at x: CGFloat) -> Int { min(count - 1, max(0, Int(x / place.width))) }

    /// The tab a finger lifted there picks; nil where it has left the row, or has slid back to the one in front.
    public func picked(at finger: CGPoint, front: Int) -> Int? {
        guard let x = ground(at: finger) else { return nil }
        let tab = tab(at: x)
        return slides && tab == front ? nil : tab
    }
}
