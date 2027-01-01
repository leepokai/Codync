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
        view.resized = { field in
            guard field.isFirstResponder, let caret = field.selectedTextRange?.end else { return }
            field.scrollRectToVisible(field.caretRect(for: caret), animated: false)
        }
        return view
    }

    func updateUIView(_ view: FieldTextViewFinder, context _: Context) { view.find() }
}
