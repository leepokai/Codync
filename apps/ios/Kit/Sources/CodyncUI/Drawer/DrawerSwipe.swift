import SwiftUI
import UIKit

/// The swipe that moves the page: it opens the drawer to the right on a tab's first page, and moves an open one either way.
struct DrawerSwipe: UIGestureRecognizerRepresentable {
    let drawer: Drawer
    let enabled: Bool

    func makeCoordinator(converter _: CoordinateSpaceConverter) -> Judge { Judge(drawer) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let swipe = UIPanGestureRecognizer()
        swipe.maximumNumberOfTouches = 1
        swipe.delegate = context.coordinator
        return swipe
    }

    func updateUIGestureRecognizer(_: UIPanGestureRecognizer, context: Context) { context.coordinator.enabled = enabled }

    func handleUIGestureRecognizerAction(_ swipe: UIPanGestureRecognizer, context _: Context) {
        switch swipe.state {
        case .began:
            swipe.setTranslation(.zero, in: swipe.view)
            swipe.view?.window?.endEditing(true)
            drawer.grab()
        case .changed: drawer.drag(by: swipe.translation(in: swipe.view).x)
        case .ended: drawer.release(velocity: swipe.velocity(in: swipe.view).x)
        case .cancelled, .failed: drawer.release(velocity: 0)
        default: break
        }
    }

    /// Whose a swipe is: the drawer's, or something's under the finger.
    @MainActor final class Judge: NSObject, UIGestureRecognizerDelegate {
        /// From this close to the screen's edge a swipe is the drawer's, however far what is under it is scrolled along.
        private static let edge: CGFloat = 24

        private let drawer: Drawer
        var enabled = false
        private weak var touched: UIView?
        /// Nothing drawn by SwiftUI under the finger keeps its swipes.
        private var given = true

        init(_ drawer: Drawer) { self.drawer = drawer }

        func gestureRecognizer(_: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            touched = touch.view
            given = !SwipeKeeper.shown.allObjects.contains { $0.window != nil && $0.bounds.contains(touch.location(in: $0)) }
            return true
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let swipe = recognizer as? UIPanGestureRecognizer else { return false }
            let moved = swipe.translation(in: swipe.view)
            guard abs(moved.x) > abs(moved.y) * 1.15 else { return false }
            if drawer.isShown { return true }
            return enabled && moved.x > 0 && given && isFree(from: swipe.location(in: swipe.view).x - moved.x)
        }

        /// Whether nothing under the finger, which came down `start` from the page's left edge, wants the swipe itself: a
        /// table or a block of code scrolled along, words being edited, a slider, or a page over the first, whose way back it is.
        private func isFree(from start: CGFloat) -> Bool {
            var responder: UIResponder? = touched
            while let here = responder {
                switch here {
                case let pages as UINavigationController: return pages.viewControllers.count < 2
                case let scroller as UIScrollView where scroller.contentSize.width > scroller.bounds.width + 1:
                    if scroller.contentOffset.x > 1, start > Self.edge { return false }
                case is UISlider: return false
                case is UITextInput where here.isFirstResponder: return false
                default: break
                }
                responder = here.next
            }
            return true
        }

        /// What scrolls waits until the swipe is known not to be the drawer's, or both would move on a slanted one.
        func gestureRecognizer(_: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            (other.view as? UIScrollView)?.panGestureRecognizer === other
        }
    }
}

extension View {
    /// A swipe that starts here is this view's own (a sound's bar), never the drawer's.
    func keepsSwipes() -> some View { background { SwipeKeeper() } }
}

/// Says where a view is that keeps its swipes: a SwiftUI gesture leaves nothing in the touched view to tell by.
private struct SwipeKeeper: UIViewRepresentable {
    @MainActor static let shown = NSHashTable<UIView>.weakObjects()

    func makeUIView(context _: Context) -> UIView {
        let place = UIView()
        place.isUserInteractionEnabled = false
        Self.shown.add(place)
        return place
    }

    func updateUIView(_: UIView, context _: Context) {}
}
