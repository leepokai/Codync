import CodyncKit
import SwiftUI
import UIKit

extension View {
    /// Draws each command word of this text field (`/<name>` of one of `commands` where it acts, the rule of
    /// `SlashCommands.capsuleWords`; with `later` false only a leading one) as the desktop's capsule: on its fill, with
    /// the command's symbol where the `/` is. `text` is the field's: a change made in code (a pick from the list, a draft put back) posts no
    /// notification, so the capsules follow it from here.
    func commandCapsules(_ commands: [SlashCommand], later: Bool, text: String, agentRegistry: @escaping (String) -> String) -> some View {
        background(CommandCapsuleHook(commands: commands, later: later, text: text, agentRegistry: agentRegistry)
            .allowsHitTesting(false).accessibilityHidden(true))
    }
}

/// The capsules sit in the field's text view under its text. The characters are never edited, so input methods (Zhuyin,
/// Pinyin), dictation, spell check, Return and the caret work as in any field, and the draft stays the plain `/<name>`
/// text. Only looks are set: a capsule's `/` is clear and widened (kern) to hold the symbol drawn over it, and its last
/// character is widened by the right padding, so what follows keeps its distance.
private struct CommandCapsuleHook: UIViewRepresentable {
    let commands: [SlashCommand]
    let later: Bool
    let text: String
    let agentRegistry: (String) -> String

    func makeCoordinator() -> CommandCapsuleLayer { CommandCapsuleLayer() }

    func makeUIView(context: Context) -> FieldTextViewFinder {
        let view = FieldTextViewFinder()
        view.found = { context.coordinator.install(on: $0) }
        return view
    }

    func updateUIView(_ view: FieldTextViewFinder, context: Context) {
        context.coordinator.agentRegistry = agentRegistry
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
    var agentRegistry: (String) -> String = { $0 }
    private weak var textView: UITextView?
    /// Holds a capsule view per line a command word takes, behind the text.
    private let backdrop = UIView()
    /// Holds each capsule's symbol, over its clear `/`.
    private let icons = UIView()
    private var sizeWatch: NSKeyValueObservation?

    /// The capsule's `field` fill, resolved per appearance.
    private static let fill = UIColor { UIColor(Palette.text).resolvedColor(with: $0).withAlphaComponent(0.06) }
    /// Marks a character a capsule widened, holding the color it had.
    private static let widened = NSAttributedString.Key("codync.capsuleWidened")

    override init() {
        super.init()
        for view in [backdrop, icons] {
            view.isUserInteractionEnabled = false
            view.accessibilityElementsHidden = true
        }
        NotificationCenter.default.addObserver(self, selector: #selector(textChanged), name: UITextView.textDidChangeNotification, object: nil)
    }

    func install(on view: UITextView) {
        if view !== textView {
            if let old = textView {
                NotificationCenter.default.removeObserver(self, name: NSTextStorage.didProcessEditingNotification, object: old.textStorage)
            }
            textView = view
            // The field restyles its text without changing it (on focus, say), which takes the widened looks off.
            NotificationCenter.default.addObserver(self, selector: #selector(textRestyled),
                                                   name: NSTextStorage.didProcessEditingNotification, object: view.textStorage)
            view.insertSubview(backdrop, at: 0)
            view.addSubview(icons)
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

    /// Posted in the middle of the storage's edit (our own too, which then finds nothing to change): redrawn after it.
    @objc private func textRestyled(_: Notification) {
        Task { [weak self] in self?.redraw() }
    }

    private func redraw() {
        guard let textView else { return }
        textView.sendSubviewToBack(backdrop)
        textView.bringSubviewToFront(icons)
        let text = textView.text ?? ""
        let words = SlashCommands.capsuleWords(text, commands: self.words.commands, later: self.words.later).map { word in
            let start = text.index(text.startIndex, offsetBy: word.lowerBound)
            let end = text.index(start, offsetBy: word.count)
            let name = text[start..<end].dropFirst()
            return (range: NSRange(start..<end, in: text), command: self.words.commands.first { $0.name == name })
        }
        Self.widen(words.map(\.range), in: textView)
        var rects: [CGRect] = [], symbols: [(SlashCommand, CGRect)] = []
        for word in words {
            let lines = Self.lines(of: word.range, on: textView)
            rects += lines
            if let command = word.command, let first = lines.first {
                // Over the `/`, which in a line read from the right is the capsule's right end.
                let x = Self.slashPastName(of: word.range, on: textView)?.minX ?? first.minX + CapsuleShape.padding
                symbols.append((command, CGRect(x: x, y: first.midY - CapsuleShape.icon / 2,
                                                width: CapsuleShape.icon, height: CapsuleShape.icon)))
            }
        }
        while backdrop.subviews.count < rects.count {
            let capsule = UIView()
            capsule.backgroundColor = Self.fill
            capsule.layer.cornerRadius = CapsuleShape.radius
            capsule.layer.cornerCurve = .continuous
            backdrop.addSubview(capsule)
        }
        for (i, capsule) in backdrop.subviews.enumerated() {
            capsule.isHidden = i >= rects.count
            if i < rects.count { capsule.frame = rects[i] }
        }
        show(symbols)
    }

    private func show(_ symbols: [(command: SlashCommand, frame: CGRect)]) {
        icons.subviews.dropFirst(symbols.count).forEach { $0.removeFromSuperview() }
        for (i, symbol) in symbols.enumerated() {
            let content = UIHostingConfiguration {
                CommandIcon(command: symbol.command, agentRegistry: agentRegistry, font: .footnote, size: CapsuleShape.icon)
                    .foregroundStyle(Palette.secondary)
                    .frame(width: CapsuleShape.icon, height: CapsuleShape.icon)
            }.margins(.all, 0)
            if i < icons.subviews.count, let view = icons.subviews[i] as? UIView & UIContentView {
                view.configuration = content
                view.frame = symbol.frame
            } else {
                let view = content.makeContentView()
                view.frame = symbol.frame
                icons.addSubview(view)
            }
        }
    }

    /// Makes the `/` of each of `words` clear and as wide as the capsule's padding, symbol and gap, its last character
    /// wider by the padding, and gives every other character that had either look (one deleted from its capsule, or typed
    /// right after it) its own back.
    private static func widen(_ words: [NSRange], in view: UITextView) {
        // An input method composing: leave the text alone; the change that ends it redraws.
        guard view.markedTextRange == nil else { return }
        let storage = view.textStorage
        let slashes = IndexSet(words.map(\.location)), ends = IndexSet(words.map { NSMaxRange($0) - 1 })
        var marked = IndexSet()
        storage.enumerateAttribute(widened, in: NSRange(location: 0, length: storage.length)) { ink, range, _ in
            if ink != nil { marked.insert(integersIn: range.location..<NSMaxRange(range)) }
        }
        guard marked != slashes.union(ends) else { return }
        storage.beginEditing()
        for i in marked {
            let one = NSRange(location: i, length: 1)
            if let ink = storage.attribute(widened, at: i, effectiveRange: nil) {
                storage.addAttribute(.foregroundColor, value: ink, range: one)
            }
            storage.removeAttribute(.kern, range: one)
            storage.removeAttribute(widened, range: one)
        }
        for i in slashes.union(ends) {
            let one = NSRange(location: i, length: 1)
            let ink = storage.attribute(.foregroundColor, at: i, effectiveRange: nil) as? UIColor ?? .label
            var look: [NSAttributedString.Key: Any] = [widened: ink, .kern: CapsuleShape.padding]
            if slashes.contains(i) {
                let font = storage.attribute(.font, at: i, effectiveRange: nil) as? UIFont ?? .preferredFont(forTextStyle: .body)
                let slot = CapsuleShape.padding + CapsuleShape.icon + CapsuleShape.gap
                look[.foregroundColor] = UIColor.clear
                look[.kern] = slot - ("/" as NSString).size(withAttributes: [.font: font]).width
            }
            storage.addAttributes(look, range: one)
        }
        storage.endEditing()
        // What is typed next never takes either look.
        if let ink = view.typingAttributes[widened] {
            view.typingAttributes[.foregroundColor] = ink
            view.typingAttributes[.kern] = nil
            view.typingAttributes[widened] = nil
        }
    }

    private static func range(_ from: Int, _ length: Int, in view: UITextView) -> UITextRange? {
        guard let start = view.position(from: view.beginningOfDocument, offset: from),
              let end = view.position(from: start, offset: length) else { return nil }
        return view.textRange(from: start, to: end)
    }

    /// The `/` of a word in a line read from the right, where it stands on the right of its name; nil in any other.
    private static func slashPastName(of word: NSRange, on view: UITextView) -> CGRect? {
        guard let slash = range(word.location, 1, in: view).map(view.firstRect),
              let end = range(NSMaxRange(word) - 1, 1, in: view).map(view.firstRect),
              slash.minX > end.minX, abs(slash.midY - end.midY) < slash.height / 2 else { return nil }
        return slash
    }

    /// Where a word stands in the text view, one rect per line it takes. The left padding is inside its widened `/`; the
    /// right edge is worked out from the last glyph, since a selection rect holds only part of the width added after it.
    private static func lines(of word: NSRange, on view: UITextView) -> [CGRect] {
        let last = NSMaxRange(word) - 1
        guard let whole = range(word.location, word.length, in: view), let end = range(last, 1, in: view) else { return [] }
        var rects = view.selectionRects(for: whole).map(\.rect).filter { $0.width > 0 && $0.height > 0 }
        // The name's last character is widened, which is the gap before the symbol over the `/`.
        if let slash = slashPastName(of: word, on: view), rects.allSatisfy({ abs($0.midY - slash.midY) < slash.height / 2 }) {
            let left = (rects.map(\.minX).min() ?? slash.minX) - Space.s2
            return [CGRect(x: left, y: slash.minY, width: slash.minX + CapsuleShape.icon + CapsuleShape.padding - left, height: slash.height)]
        }
        if let tail = rects.indices.last {
            let font = view.textStorage.attribute(.font, at: last, effectiveRange: nil) as? UIFont ?? .preferredFont(forTextStyle: .body)
            let glyph = (view.textStorage.string as NSString).substring(with: NSRange(location: last, length: 1))
            let right = view.firstRect(for: end).minX + (glyph as NSString).size(withAttributes: [.font: font]).width + CapsuleShape.padding
            // Kept inside the text view, which clips (it scrolls past eight lines).
            rects[tail].size.width = min(right, view.bounds.width) - rects[tail].minX
        }
        return rects
    }
}
