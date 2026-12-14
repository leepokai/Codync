import SwiftUI
import UIKit

/// Touch and hold, then drag: a row of a custom list moved to another place, outside the system `List`. UIKit's long press
/// rather than SwiftUI's: once it holds it cancels the touches of the buttons under the finger (no tap fires on release),
/// and moving more than `allowableMovement` before then fails it, so the scroll view scrolls instead.
struct LongPressDrag: UIGestureRecognizerRepresentable {
    var enabled = true
    /// Held: the drag begins.
    let lift: () -> Void
    /// How far the finger moved down (negative: up) since it lifted.
    let move: (CGFloat) -> Void
    /// Released (`true`), or cancelled by the system (`false`).
    let end: (Bool) -> Void

    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        let press = UILongPressGestureRecognizer()
        press.minimumPressDuration = 0.35
        press.allowableMovement = 10
        return press
    }

    func updateUIGestureRecognizer(_ recognizer: UILongPressGestureRecognizer, context: Context) {
        recognizer.isEnabled = enabled
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func handleUIGestureRecognizerAction(_ recognizer: UILongPressGestureRecognizer, context: Context) {
        let y = context.converter.location(in: .global).y
        switch recognizer.state {
        case .began:
            context.coordinator.start = y
            context.coordinator.lifted = true
            lift()
        case .changed: move(y - context.coordinator.start)
        case .ended, .cancelled, .failed:
            // A press let go before it held never lifted anything.
            guard context.coordinator.lifted else { return }
            context.coordinator.lifted = false
            end(recognizer.state == .ended)
        default: break
        }
    }

    final class Coordinator {
        var start: CGFloat = 0
        var lifted = false
    }
}
