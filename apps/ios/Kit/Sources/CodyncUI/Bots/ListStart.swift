import CodyncKit
import SwiftUI

/// A list's first row, with nothing in it: where a tap on the list's own tab brings it back to (`returnsToStart`).
public struct ListStart: View {
    fileprivate static let id = "list-start"

    public init() {}

    public var body: some View { Color.clear.frame(height: 0).id(Self.id).accessibilityHidden(true) }
}

public extension View {
    /// Brings the list back to its `ListStart` whenever `taps` changes.
    func returnsToStart(_ taps: Int) -> some View { modifier(ReturnsToStart(taps: taps)) }
}

private struct ReturnsToStart: ViewModifier {
    let taps: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        ScrollViewReader { list in
            content.onChange(of: taps) {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { list.scrollTo(ListStart.id, anchor: .top) }
            }
        }
    }
}
