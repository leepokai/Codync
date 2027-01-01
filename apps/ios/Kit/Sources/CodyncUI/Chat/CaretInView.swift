import SwiftUI
import UIKit

extension View {
    /// This text field shows the line being typed when its height changes too. Its text view stays scrolled where it was, so as a
    /// list opened over a long message, that line went under the end of the field.
    func keepsCaretInView() -> some View {
        background(CaretHook().allowsHitTesting(false).accessibilityHidden(true))
    }
}

private struct CaretHook: UIViewRepresentable {
    func makeUIView(context _: Context) -> FieldTextViewFinder {
        let view = FieldTextViewFinder()
        view.found = { field in
            if !field.subviews.contains(where: { $0 is CaretKeeper }) { field.addSubview(CaretKeeper(frame: field.bounds)) }
        }
        return view
    }

    func updateUIView(_ view: FieldTextViewFinder, context _: Context) { view.find() }
}

/// Lies unseen in a text view and has its size, so it is laid out again with every change of that, and only then: what a
/// finger scrolls stays where it is.
private final class CaretKeeper: UIView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
    }

    @available(*, unavailable) required init?(coder _: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let field = superview as? UITextView, field.isFirstResponder, let caret = field.selectedTextRange?.end else { return }
        let line = field.caretRect(for: caret), height = field.bounds.height
        let nearest = max(min(field.contentOffset.y, line.minY), line.maxY - height)
        // Never past the end of the text: a caret is a little taller than its line. Set here, as `scrollRectToVisible` does
        // nothing in the package's tests, which run without an app.
        let offset = max(0, min(nearest, field.contentSize.height - height))
        if offset != field.contentOffset.y { field.setContentOffset(CGPoint(x: field.contentOffset.x, y: offset), animated: false) }
    }
}
