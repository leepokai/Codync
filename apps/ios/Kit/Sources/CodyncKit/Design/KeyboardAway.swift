import SwiftUI
import UIKit

/// What a finger does to have the keyboard go (Android `KeyboardGesture`).
public enum KeyboardGesture: String, Sendable { case tap, drag }

extension View {
    /// For the app's root: a drag down, or a tap where there is nothing to press, puts the keyboard away, on every page and in
    /// every sheet and dialog, whatever is typed there (Android `putsKeyboardAway`). `stayed` hears of a keyboard that is still
    /// up a moment later, which is this not working.
    public func putsKeyboardAway(stayed: @escaping (KeyboardGesture) -> Void = { _ in }) -> some View {
        background(KeyboardAwayListener(stayed: stayed).frame(width: 0, height: 0))
    }
}

private struct KeyboardAwayListener: UIViewRepresentable {
    let stayed: (KeyboardGesture) -> Void

    func makeUIView(context: Context) -> Probe {
        let view = Probe()
        view.away.stayed = stayed
        return view
    }

    func updateUIView(_ view: Probe, context: Context) {}

    final class Probe: UIView {
        let away = KeyboardAway()

        override func didMoveToWindow() {
            super.didMoveToWindow()
            away.listen(in: window)
        }
    }
}

/// Hears the fingers in a window while something is typed there. What is under them scrolls or is pressed as ever, and a tap
/// on that is no tap on empty ground. Only what moves a sheet waits, so that this drag is about the keyboard alone.
@MainActor public final class KeyboardAway: NSObject, UIGestureRecognizerDelegate {
    /// The fields that see to their keyboard themselves.
    public static let leftOut = NSHashTable<UIView>.weakObjects()

    let tap = UITapGestureRecognizer()
    let drag = UIPanGestureRecognizer()
    var stayed: (KeyboardGesture) -> Void = { _ in }
    /// What is typed in, or was last.
    private weak var field: UIView?
    /// Whether the keyboard is on the screen: a hardware keyboard types without it.
    private var isUp = false
    /// The finger, and when and where it came down.
    private weak var finger: UITouch?
    private var touched: TimeInterval = 0
    private var landed = CGPoint.zero
    private var check: Task<Void, Never>?

    override init() {
        super.init()
        tap.addTarget(self, action: #selector(tapped))
        drag.addTarget(self, action: #selector(dragged))
        drag.maximumNumberOfTouches = 1
        for gesture in [tap, drag] {
            gesture.delegate = self
            gesture.cancelsTouchesInView = false
            gesture.delaysTouchesEnded = false
        }
        for name in [UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(editingBegan), name: name, object: nil)
        }
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardCame), name: UIResponder.keyboardDidShowNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardMoves), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
    }

    func listen(in window: UIWindow?) {
        for gesture in [tap, drag] {
            gesture.view?.removeGestureRecognizer(gesture)
            window?.addGestureRecognizer(gesture)
        }
    }

    @objc private func editingBegan(_ note: Notification) { field = note.object as? UIView }

    /// A sign-in's terminal and a web page are typed in without saying so.
    @objc private func keyboardCame() {
        if field?.isFirstResponder != true { field = tap.view?.typedIn }
    }

    /// One that goes, or that a hardware keyboard stands in for, moves below the screen, if iOS tells of it at all.
    @objc private func keyboardMoves(_ note: Notification) {
        guard let screen = note.object as? UIScreen, let end = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
        isUp = end.minY < screen.bounds.maxY
    }

    @objc private func tapped() { putAway(.tap) }
    @objc private func dragged() { if drag.state == .began { putAway(.drag) } }

    func putAway(_ by: KeyboardGesture) {
        guard let field else { return }
        field.window?.endEditing(true)
        check = Task { [weak self, weak field] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, field?.isFirstResponder == true else { return }
            self?.stayed(by)
        }
    }

    public func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        // Whatever is touched next may ask for the keyboard again.
        check?.cancel()
        guard isUp, let field, field.isFirstResponder, !Self.leftOut.contains(field) else { return false }
        finger = touch
        touched = touch.timestamp
        landed = touch.location(in: nil)
        let under = touch.view.map { Array(sequence(first: $0, next: \.superview)) } ?? []
        let text = under.first { $0 is UITextInput }
        if gesture === drag { return text?.takesDrags != true }
        // A tap in a text puts the cursor there. A control has no gesture that would come before this one: a system bar's button
        // asks whether the finger is still on it only once the keyboard goes, and a half-height sheet has gone down by then.
        return text == nil && !under.contains { ($0 as? UIControl)?.isPressable == true }
    }

    public func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard gesture === drag else { return true }
        // Not the pan's own count: that leaves out the ten points a finger comes before the pan asks, so it is zero right there.
        guard let now = finger?.location(in: nil) else { return false }
        return now.y - landed.y > abs(now.x - landed.x) && !isHeld
    }

    /// Held before it moves, the finger picks words or lifts a row.
    private var isHeld: Bool {
        guard let finger else { return false }
        return finger.timestamp - touched >= 0.5
            || finger.gestureRecognizers?.contains { $0 is UILongPressGestureRecognizer && [.began, .changed].contains($0.state) } == true
    }

    public func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool {
        gesture === drag
    }

    public func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        gesture === drag && other.movesSheet
    }
}

private extension UIView {
    /// What has the keyboard, in here. Each view is asked once: `.first` of a lazy map asks the one it finds again, which
    /// doubles the work at every level down to it.
    var typedIn: UIView? {
        if isFirstResponder { return self }
        for view in subviews {
            if let typedIn = view.typedIn { return typedIn }
        }
        return nil
    }

    /// A drag on this text is its own: it scrolls in its box, or moves the ends of what is selected.
    var takesDrags: Bool {
        if let scroller = self as? UIScrollView, scroller.isScrollEnabled, scroller.contentSize.height > scroller.bounds.height + 1 { return true }
        return (self as? UITextInput)?.selectedTextRange?.isEmpty == false
    }
}

private extension UIControl {
    /// A system bar draws its page's title as a control too, with nothing to press.
    var isPressable: Bool { isEnabled && (!allControlEvents.isEmpty || isContextMenuInteractionEnabled) }
}

private extension UIGestureRecognizer {
    /// A sheet is dragged down by the view round its page, and by the page itself once that has nothing more above to scroll
    /// to. That view tells a sheet's page, not its presenter: the share sheet's is in another app.
    var movesSheet: Bool {
        if isRoundSheet { return true }
        guard self is UIPanGestureRecognizer, let scroller = view as? UIScrollView,
              scroller.contentOffset.y <= -scroller.adjustedContentInset.top else { return false }
        return sequence(first: scroller as UIView, next: \.superview).contains { $0.gestureRecognizers?.contains(where: \.isRoundSheet) == true }
    }

    /// The drag of the view round a sheet, which no view controller has.
    private var isRoundSheet: Bool {
        guard self is UIPanGestureRecognizer, let view, !(view is UIWindow) else { return false }
        return !sequence(first: view as UIResponder, next: \.next).contains { $0 is UIViewController }
    }
}
