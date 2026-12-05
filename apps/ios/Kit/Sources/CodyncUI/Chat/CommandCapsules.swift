import CodyncKit
import SwiftUI
import UIKit

extension View {
    /// Draws each command word of this text field (`/<name>` of one of `commands` where it acts, the rule of
    /// `SlashCommands.capsuleWords`; with `later` false only a leading one) on the capsule's fill, as the desktop's
    /// capsules. `text` is the field's: a change made in code (a pick from the list, a draft put back) posts no
    /// notification, so the capsules follow it from here.
    func commandCapsules(_ commands: [SlashCommand], later: Bool, text: String) -> some View {
        background(CommandCapsuleHook(commands: commands, later: later, text: text).allowsHitTesting(false).accessibilityHidden(true))
    }
}

/// The capsules sit in the field's text view under its text, drawn beside it, never into it: the text storage is never
/// touched, so input methods (Zhuyin, Pinyin), dictation, spell check, Return and the caret work as in any field, and the
/// draft stays the plain `/<name>` text.
private struct CommandCapsuleHook: UIViewRepresentable {
    let commands: [SlashCommand]
    let later: Bool
    let text: String

    func makeCoordinator() -> CommandCapsuleLayer { CommandCapsuleLayer() }

    func makeUIView(context: Context) -> FieldTextViewFinder {
        let view = FieldTextViewFinder()
        view.found = { context.coordinator.install(on: $0) }
        return view
    }

    func updateUIView(_ view: FieldTextViewFinder, context: Context) {
        context.coordinator.words = (commands, later)
        view.find()
    }
}

/// The capsules of one text view: redrawn when its text, layout or the commands change.
@MainActor final class CommandCapsuleLayer: NSObject {
    var words: (commands: [SlashCommand], later: Bool) = ([], true) {
        // Set on every update (each change of the text too), before the field has put the new text in: drawn on the next turn.
        didSet { Task { [weak self] in self?.redraw() } }
    }
    private weak var textView: UITextView?
    /// Holds a capsule view per line a command word takes, behind the text.
    private let backdrop = UIView()
    private var sizeWatch: NSKeyValueObservation?

    /// The capsule's `field` fill, resolved per appearance.
    private static let fill = UIColor { UIColor(Palette.text).resolvedColor(with: $0).withAlphaComponent(0.06) }

    override init() {
        super.init()
        backdrop.isUserInteractionEnabled = false
        backdrop.isAccessibilityElement = false
        NotificationCenter.default.addObserver(self, selector: #selector(textChanged), name: UITextView.textDidChangeNotification, object: nil)
    }

    func install(on view: UITextView) {
        if view !== textView {
            textView = view
            view.insertSubview(backdrop, at: 0)
            // Wrapping, a width change and the field growing all change the content size.
            sizeWatch = view.observe(\.contentSize) { [weak self] _, _ in
                MainActor.assumeIsolated { self?.redraw() }
            }
        }
        redraw()
    }

    @objc private func textChanged(_ note: Notification) {
        if note.object as AnyObject? === textView { redraw() }
    }

    private func redraw() {
        guard let textView else { return }
        textView.sendSubviewToBack(backdrop)
        let text = textView.text ?? ""
        let rects = SlashCommands.capsuleWords(text, commands: words.commands, later: words.later).flatMap { word in
            Self.lines(of: word, in: text, on: textView)
        }
        while backdrop.subviews.count < rects.count {
            let capsule = UIView()
            capsule.backgroundColor = Self.fill
            capsule.layer.cornerCurve = .continuous
            backdrop.addSubview(capsule)
        }
        for (i, capsule) in backdrop.subviews.enumerated() {
            capsule.isHidden = i >= rects.count
            guard i < rects.count else { continue }
            capsule.frame = rects[i]
            capsule.layer.cornerRadius = rects[i].height / 2
        }
    }

    /// Where a word (character offsets in `text`) stands in the text view, one rect per line it takes, a little wider
    /// than its glyphs, as the capsule's padding.
    private static func lines(of word: Range<Int>, in text: String, on view: UITextView) -> [CGRect] {
        let start = text.index(text.startIndex, offsetBy: word.lowerBound)
        let end = text.index(start, offsetBy: word.count)
        let offset = text.utf16.distance(from: text.startIndex, to: start)
        guard let from = view.position(from: view.beginningOfDocument, offset: offset),
              let to = view.position(from: from, offset: text.utf16.distance(from: start, to: end)),
              let range = view.textRange(from: from, to: to) else { return [] }
        // Kept inside the text view, which clips (it scrolls past eight lines): a word at a line's start has no padding.
        let inside = view.bounds.width
        return view.selectionRects(for: range).map(\.rect).filter { $0.width > 0 && $0.height > 0 }.map {
            let wide = $0.insetBy(dx: -4, dy: 0)
            return CGRect(x: max(wide.minX, 0), y: wide.minY, width: min(wide.maxX, inside) - max(wide.minX, 0), height: wide.height)
        }
    }
}
