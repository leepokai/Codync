import CodyncKit
import SwiftUI
import UIKit

extension View {
    /// Where it `keeps` the keyboard, no tap or drag beside this `TextField(axis: .vertical)` puts that away (`KeyboardAway`),
    /// as in a chat, whose messages are read and scrolled while one is typed.
    func keepsKeyboard(_ keeps: Bool) -> some View {
        background { if keeps { KeptKeyboard().allowsHitTesting(false).accessibilityHidden(true) } }
    }
}

private struct KeptKeyboard: UIViewRepresentable {
    func makeUIView(context: Context) -> FieldTextViewFinder {
        let view = FieldTextViewFinder()
        view.found = { KeyboardAway.leftOut.add($0) }
        return view
    }

    func updateUIView(_ view: FieldTextViewFinder, context: Context) { view.find() }
}

/// Finds the `UITextView` behind a SwiftUI `TextField(axis: .vertical)` it is the background of, once it has its place in
/// a window and again after each update (SwiftUI may replace it). The hooks that reach the field's UIKit side use it
/// (`pastesImages`, `commandCapsules`, `keepsCaretInView`, `keepsKeyboard`).
final class FieldTextViewFinder: UIView {
    var found: ((UITextView) -> Void)?
    /// The text view found last; searched again only once it has left the window.
    private weak var current: UITextView?

    override func didMoveToWindow() {
        super.didMoveToWindow()
        find()
    }

    /// It may reach the window before it has its size, where nothing is under it yet.
    override func layoutSubviews() {
        super.layoutSubviews()
        find()
    }

    /// The field's own text view: the nearest one, going up from the hook (the field's background), that sits under the
    /// hook's middle. A chat holds other text views (its messages), so being nearby isn't enough.
    func find() {
        guard window != nil else { return }
        if let current, current.window != nil { return }
        Task { [weak self] in
            guard let self, let window = self.window else { return }
            let middle = self.convert(CGPoint(x: self.bounds.midX, y: self.bounds.midY), to: window)
            var ancestor = self.superview
            while let view = ancestor {
                if let textView = view.descendants(UITextView.self).first(where: {
                    $0.convert($0.bounds, to: window).contains(middle)
                }) {
                    self.current = textView
                    self.found?(textView)
                    return
                }
                ancestor = view.superview
            }
        }
    }
}

private extension UIView {
    func descendants<T: UIView>(_ type: T.Type) -> [T] {
        subviews.flatMap { subview in (subview as? T).map { [$0] } ?? subview.descendants(type) }
    }
}
