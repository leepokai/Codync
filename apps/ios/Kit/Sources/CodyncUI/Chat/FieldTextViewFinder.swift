import UIKit

/// Finds the `UITextView` behind a SwiftUI `TextField(axis: .vertical)` it is the background of, once it's in a window
/// and again after each update (SwiftUI may replace it). The hooks that reach the field's UIKit side use it
/// (`pastesImages`, `commandCapsules`, `keepsCaretInView`).
final class FieldTextViewFinder: UIView {
    var found: ((UITextView) -> Void)?
    /// The field has another size, and its text view too by now.
    var resized: ((UITextView) -> Void)?
    /// The text view found last; searched again only once it has left the window.
    private weak var current: UITextView?
    private var size = CGSize.zero

    override func didMoveToWindow() {
        super.didMoveToWindow()
        find()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard resized != nil, bounds.size != size else { return }
        size = bounds.size
        // The field's background, this one, can be laid out before the text view over it.
        Task { [weak self] in
            if let self, let current = self.current { self.resized?(current) }
        }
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
