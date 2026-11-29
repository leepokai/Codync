import SwiftUI
import UIKit
import UniformTypeIdentifiers

extension View {
    /// The system Paste in this text field (its edit menu, ⌘V) also takes images: they go to `attach` (the box's
    /// attachments, as + → Paste does) and text still lands in the field as plain text. nil: the field pastes text only.
    func pastesImages(_ attach: (([NSItemProvider]) -> Void)?) -> some View {
        background(ImagePasteHook(attach: attach).allowsHitTesting(false).accessibilityHidden(true))
    }
}

/// SwiftUI's `TextField` has no image paste before iOS 27 (`onPasteCommand`), and its `UITextView` offers Paste for
/// an image only while it edits rich text (`allowsEditingTextAttributes`). This finds the field's text view beside it,
/// turns that on while the clipboard holds an image, and takes the images out of the paste.
private struct ImagePasteHook: UIViewRepresentable {
    let attach: (([NSItemProvider]) -> Void)?

    func makeCoordinator() -> ImagePasteDelegate { ImagePasteDelegate() }

    func makeUIView(context: Context) -> FinderView {
        let view = FinderView()
        view.found = { context.coordinator.install(on: $0) }
        return view
    }

    func updateUIView(_ view: FinderView, context: Context) {
        context.coordinator.attach = attach
        view.find()
    }

    /// Looks for the field's text view once it's in a window, and again after each update (SwiftUI may replace it).
    final class FinderView: UIView {
        var found: ((UITextView) -> Void)?
        /// The text view found last; searched again only once it has left the window.
        private weak var current: UITextView?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            find()
        }

        /// The field's own text view: the nearest one, going up from the hook (the field's background), that sits
        /// under the hook's middle. A chat holds other text views (its messages), so being nearby isn't enough.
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
}

/// Takes the image items out of a paste for the box's attachments; the rest pastes as plain text.
@MainActor final class ImagePasteDelegate: NSObject, UITextPasteDelegate {
    var attach: (([NSItemProvider]) -> Void)? {
        // Set on every keystroke: the clipboard is read again only when the box starts or stops taking files.
        didSet { if (oldValue == nil) != (attach == nil) { refresh() } }
    }
    private weak var textView: UITextView?
    /// The image items of the paste under way, attached together once UIKit has gone through all its items.
    private var pasted: [NSItemProvider] = []
    /// While the field edits: notices a copy made in another app (Split View, Universal Clipboard), which posts nothing here.
    private var watch: Task<Void, Never>?

    override init() {
        super.init()
        // Copied here, or in another app before coming back: Paste follows what the clipboard holds now.
        for name in [UIPasteboard.changedNotification, UIScene.didActivateNotification, UIApplication.didBecomeActiveNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(clipboardMayHaveChanged), name: name, object: nil)
        }
        NotificationCenter.default.addObserver(self, selector: #selector(editingBegan), name: UITextView.textDidBeginEditingNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(editingEnded), name: UITextView.textDidEndEditingNotification, object: nil)
    }

    func install(on view: UITextView) {
        if view !== textView {
            textView = view
            view.pasteDelegate = self
        }
        refresh()
    }

    @objc private func clipboardMayHaveChanged() { refresh() }

    @objc private func editingBegan(_ note: Notification) {
        refresh()
        guard note.object as AnyObject? === textView else { return }
        watch?.cancel()
        watch = Task { [weak self] in
            var seen = UIPasteboard.general.changeCount
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self else { return }
                // The count reads no content and shows no paste notice.
                let count = UIPasteboard.general.changeCount
                if count != seen { seen = count; refresh() }
            }
        }
    }

    @objc private func editingEnded(_ note: Notification) {
        guard note.object as AnyObject? === textView else { return }
        watch?.cancel()
        watch = nil
    }

    /// Rich-text editing (what lets UIKit offer Paste for an image) stays on only while it's needed, since it also
    /// brings the Format menu and ⌘B / ⌘I. `hasImages` reads no content and shows no paste notice.
    private func refresh() {
        textView?.allowsEditingTextAttributes = attach != nil && UIPasteboard.general.hasImages
    }

    /// Called once per clipboard item: the images are kept to be attached together, in their order, with one event.
    func textPasteConfigurationSupporting(_ textPasteConfigurationSupporting: any UITextPasteConfigurationSupporting,
                                          transform item: any UITextPasteItem) {
        let provider = item.itemProvider
        guard attach != nil, ImagePasteDelegate.attaches(provider) else { return item.setDefaultResult() }
        if pasted.isEmpty {
            // When no text comes along, UIKit may never combine the items: attach them on the next turn instead.
            Task { [weak self] in self?.attachPasted() }
        }
        pasted.append(provider)
        item.setNoResult()
    }

    /// The field holds plain text: what's pasted takes the field's own font and color, never the copied page's.
    func textPasteConfigurationSupporting(_ textPasteConfigurationSupporting: any UITextPasteConfigurationSupporting,
                                          combineItemAttributedStrings itemStrings: [NSAttributedString],
                                          for textRange: UITextRange) -> NSAttributedString {
        attachPasted()
        let text = itemStrings.map(\.string).joined()
        return NSAttributedString(string: text, attributes: textView?.typingAttributes ?? [:])
    }

    private func attachPasted() {
        guard !pasted.isEmpty else { return }
        let providers = pasted
        pasted = []
        attach?(providers)
    }

    /// An item that is a picture (a copied photo, a picture copied from a page with its link) attaches. One that also
    /// carries plain text (spreadsheet cells, which come with a rendering of themselves) pastes its text, as text,
    /// links and other files always did.
    nonisolated static func attaches(_ provider: NSItemProvider) -> Bool {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        return types.contains { $0.conforms(to: .image) } && !types.contains { $0.conforms(to: .plainText) }
    }
}

private extension UIView {
    func descendants<T: UIView>(_ type: T.Type) -> [T] {
        subviews.flatMap { subview in (subview as? T).map { [$0] } ?? subview.descendants(type) }
    }
}
