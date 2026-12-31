#if DEBUG
import CodyncKit
import UIKit

/// Where the texts of the app's windows are, and what is wrong with them (docs/guides/ui-screenshots.md#text-that-fits).
/// The rules are the desktop's (apps/desktop/e2e/screenshots/text-fit.ts), read from the layers SwiftUI draws into, for it
/// tells nobody where it cut a text. One may not
///
/// - stick out of the box it stands on (a pill, a card, a button);
/// - lie over another text or an icon;
/// - be cut by what holds it, nor down to its "…" alone, nor at all when it is a phrase of the app's own, but for the hint
///   in an empty field, which is gone with the first letter;
/// - run down a column a few letters wide;
///
/// and a page may not be wider than its window. What scrolls is measured whole, in view or not.
@MainActor
struct TextRuler: Equatable {
    /// How a screen is looked at: as wide as the phone or `width` points, with the system's text at the size `text`.
    struct Look {
        let name: String
        var width: CGFloat?
        let text: UIContentSizeCategory
    }

    /// Whether this run measures the screens instead of taking their pictures.
    static let isMeasuring = ProcessInfo.processInfo.environment["CODYNC_UI_TEXT_FIT"] != nil

    /// Where a text has the least room: the narrowest phones and the largest texts, which stand in for the languages with
    /// longer words too.
    static let looks = [
        Look(name: "own-L", text: .large),
        Look(name: "320-L", width: 320, text: .large),
        Look(name: "375-XXXL", width: 375, text: .extraExtraExtraLarge),
        Look(name: "320-XXXL", width: 320, text: .extraExtraExtraLarge),
        Look(name: "own-AX3", text: .accessibilityExtraLarge),
        Look(name: "375-AX5", width: 375, text: .accessibilityExtraExtraExtraLarge),
    ]

    /// Less than this, in points, is rounding, not a sight.
    private nonisolated static let slack: CGFloat = 1

    /// Something to read or an icon.
    fileprivate struct Piece: Equatable {
        let isText: Bool
        /// Whether it is one of the symbols, or an emoji, that are drawn as texts are: a square with air around what it shows.
        let isSymbol: Bool
        /// All of it, and as much of it as shows, but for how far its page has scrolled: what is in `view`.
        let whole: Box, shown: Box, view: Box
        /// When it is drawn, and the turns of the layers it lies in that scroll.
        let turn: Int, scrollers: [Int]
        /// What a label of UIKit's says, and whether it leaves out the end of it; SwiftUI's text tells neither.
        let words: String?, endsEarly: Bool

        /// Where its letters are: a font leaves some of a line free above and below them.
        var letters: Box {
            let beside = isSymbol ? whole.width * 0.15 : 0
            let free = isSymbol ? whole.height * 0.15 : isText ? min(whole.height * 0.2, 6) : TextRuler.slack
            return Box(left: max(shown.left, whole.left + beside), top: max(shown.top, whole.top + free),
                       right: min(shown.right, whole.right - beside), bottom: min(shown.bottom, whole.bottom - free))
        }
    }

    /// A box that can be seen; nothing under a solid one shows through.
    fileprivate struct Fill: Equatable {
        let box: Box, isSolid: Bool, turn: Int, scrollers: [Int]
    }

    /// What VoiceOver reads, and where; of a picture, what it shows.
    fileprivate struct Name: Equatable {
        let box: Box, words: String, isPicture: Bool
    }

    /// Where a layer lies: what of it can show, but for how far its page has scrolled.
    fileprivate struct Place {
        var view = Box.everywhere
        var scrollers: [Int] = []
    }

    private let text: UIContentSizeCategory
    /// A text of the page in its usual size.
    private let body: UIFont
    /// How wide the page is.
    private let width: CGFloat
    private var pieces: [Piece] = []
    private var fills: [Fill] = []
    private var names: [Name] = []
    private var widePages: [CGFloat] = []
    private var turns = 0

    /// Reads what `windows` show now, with the text at the size `text`.
    init(_ windows: [UIWindow], text: UIContentSizeCategory) {
        self.text = text
        body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: UITraitCollection(preferredContentSizeCategory: text))
        let windows = windows.filter { !$0.isHidden }
        width = windows.map(\.bounds.width).min() ?? 0
        for window in windows {
            walk(window.layer, Place())
            name(window)
        }
    }
}

// MARK: - Reading the windows

private extension TextRuler {
    mutating func walk(_ layer: CALayer, _ outer: Place) {
        let owner = layer.delegate.map { String(describing: type(of: $0)) } ?? ""
        // iOS lays out its own menus.
        guard !layer.isHidden, layer.opacity > 0.05, !owner.hasPrefix("_UIContextMenu") else { return }
        turns += 1
        let turn = turns
        let whole = Box(layer.convert(layer.bounds, to: nil))
        let kind = String(describing: type(of: layer))
        if kind == "CALayer" || kind.contains("Shape") {
            let fill = max(layer.backgroundColor?.alpha ?? 0, (layer as? CAShapeLayer)?.fillColor?.alpha ?? 0)
            let box = whole.cut(to: outer.view)
            if fill > 0.02 || layer.borderWidth > 0, box.shows() { fills.append(Fill(box: box, isSolid: fill > 0.6, turn: turn, scrollers: outer.scrollers)) }
        }
        let label = layer.delegate as? UILabel
        let words = label?.text
        let isText = kind == "CGDrawingLayer" && layer.contents != nil || words?.isEmpty == false
        if isText || kind == "ImageLayer", whole.shows(0.5) {
            let isSymbol = isText && words == nil && whole.height < body.lineHeight * 1.5 && abs(whole.width - whole.height) < whole.height * 0.2
            pieces.append(Piece(isText: isText, isSymbol: isSymbol, whole: whole, shown: whole.cut(to: outer.view), view: outer.view,
                                turn: turn, scrollers: outer.scrollers,
                                words: words, endsEarly: label?.endsEarly == true && label?.isHint == false))
        }
        var place = outer
        cut(&place, by: layer, whole, turn)
        for below in layer.sublayers ?? [] { walk(below, place) }
    }

    /// Only what is in `layer` shows of what lies in it when it clips, unless it scrolls or fades out there. One that
    /// doesn't clip scrolls all the same (`scrollClipDisabled`).
    mutating func cut(_ place: inout Place, by layer: CALayer, _ whole: Box, _ turn: Int) {
        let clips = layer.masksToBounds || layer.mask != nil
        var (across, down) = (false, layer.mask != nil)
        if let scroller = layer.delegate as? UIScrollView {
            across = scroller.contentSize.width > scroller.bounds.width + Self.slack
            down = scroller.contentSize.height > scroller.bounds.height + Self.slack
            guard clips || across || down else { return }
            down = down || !across
            place.scrollers.append(turn)
            if across, scroller.alwaysBounceVertical, !scroller.alwaysBounceHorizontal { widePages.append(scroller.contentSize.width - scroller.bounds.width) }
        }
        let (edge, free) = (clips ? whole.cut(to: place.view) : place.view, Box.everywhere)
        place.view = Box(left: across ? free.left : edge.left, top: down ? free.top : edge.top,
                         right: across ? free.right : edge.right, bottom: down ? free.bottom : edge.bottom)
    }

    mutating func name(_ element: NSObject, depth: Int = 0) {
        if element.isAccessibilityElement, let words = element.accessibilityLabel, !words.isEmpty {
            names.append(Name(box: Box(element.accessibilityFrame), words: words, isPicture: element.accessibilityTraits.contains(.image)))
        }
        guard depth < 60 else { return }
        var below = element.accessibilityElements as? [NSObject] ?? []
        if below.isEmpty {
            let count = element.accessibilityElementCount()
            if count != NSNotFound, count > 0 { below = (0..<min(count, 500)).compactMap { element.accessibilityElement(at: $0) as? NSObject } }
        }
        if below.isEmpty { below = (element as? UIView)?.subviews ?? [] }
        for each in below where each !== element { name(each, depth: depth + 1) }
    }
}

// MARK: - What is wrong

extension TextRuler {
    /// What is wrong with the texts; nothing when all fit.
    var problems: [String] {
        let seen = pieces.filter { $0.shown.shows(0.5) && !isCovered($0) }
        let texts = seen.filter(\.isText)
        guard !texts.isEmpty else { return ["no text was found: SwiftUI draws it in other layers than before (TextRuler.swift)"] }
        let found = widePages.map { "the page is \($0.short) wider than its window" } + texts.flatMap(problems(with:)) + overlaps(of: seen)
        return NSOrderedSet(array: found).compactMap { $0 as? String }
    }

    private func problems(with piece: Piece) -> [String] {
        let (whole, letters, view) = (piece.whole, piece.letters, piece.view)
        var found: [String] = []
        if whole.width - piece.shown.width > Self.slack { found.append("is cut off by \((whole.width - piece.shown.width).short)") }
        let free = min(whole.height * 0.2, 6)
        let hidden = max(view.top - (whole.top + free), whole.bottom - free - view.bottom)
        if hidden > Self.slack { found.append("is cut off by \(hidden.short) from below or above") }
        let lines = whole.height / body.lineHeight
        // Of the largest text no phone holds that many letters: there two fifths of its width will do.
        if lines >= 3.5, whole.width < min(body.pointSize * 5, width * 0.4) { found.append("runs down a column \(whole.width.short) wide") }
        // VoiceOver's name for a symbol isn't what it shows.
        let words = piece.isSymbol ? "" : piece.words ?? names.first { !$0.isPicture && $0.box.isSame(as: whole) }?.words ?? ""
        if lines < 1.5, words.count > 3, whole.width < min(whole.height / 1.2, body.pointSize) * 1.2 {
            found.append("has no room but for its “…”, \(whole.width.short) wide")
        } else if L10n.phrases.contains(L10n.counted(words)), piece.words == nil ? isCut(words, to: whole) : piece.endsEarly {
            found.append("is the app's own and ends in “…”")
        }
        if let box = ground(of: piece) {
            let across = max(box.left - letters.left, letters.right - box.right)
            let down = max(box.top - letters.top, letters.bottom - box.bottom)
            if across > Self.slack { found.append("sticks out of its box by \(across.short)") }
            if down > Self.slack { found.append("sticks out of its box by \(down.short), above or below") }
        }
        return found.map { "\(name(of: piece)) \($0)" }
    }

    /// The box a text stands on: the smallest under its middle, from the last one on that nothing shows through.
    private func ground(of piece: Piece) -> Box? {
        let under = fills.filter { $0.turn < piece.turn && $0.scrollers == piece.scrollers && $0.box.contains(piece.shown.middle) }
        let from = under.lastIndex(where: \.isSolid) ?? under.startIndex
        return under[from...].map(\.box).min { $0.width * $0.height < $1.width * $1.height }
    }

    /// Whether a box this size has lost the end of a phrase: whatever the text's style, which nobody tells, either its
    /// lines aren't this high or the phrase is longer than they are.
    private func isCut(_ phrase: String, to box: Box) -> Bool {
        // A bar's text grows only so far.
        let sizes = [text, .large, .extraExtraLarge].filter { $0 <= text }.map { UITraitCollection(preferredContentSizeCategory: $0) }
        let styles: [UIFont.TextStyle] = [.largeTitle, .title1, .title2, .title3, .headline, .body, .callout, .subheadline, .footnote, .caption1, .caption2]
        let fits = sizes.flatMap { size in styles.map { UIFont.preferredFont(forTextStyle: $0, compatibleWith: size) } }.flatMap { font in
            [0, 2, 3, 4].compactMap { spacing -> Bool? in
                let lines = ((box.height + spacing) / (font.lineHeight + spacing)).rounded()
                guard lines >= 1, abs(lines * (font.lineHeight + spacing) - spacing - box.height) < 1.4 else { return nil }
                return (phrase as NSString).size(withAttributes: [.font: font]).width <= lines * box.width + 2
            }
        }
        return !fits.isEmpty && !fits.contains(true)
    }

    private func overlaps(of seen: [Piece]) -> [String] {
        let down = seen.map { ($0, $0.letters) }.sorted { $0.1.top < $1.1.top }
        var found: [String] = []
        for (index, (one, first)) in down.enumerated() {
            for (other, second) in down[(index + 1)...] {
                guard second.top < first.bottom else { break }
                guard one.isText || other.isText, one.scrollers == other.scrollers else { continue }
                // A control draws its label once for each of its looks.
                guard !one.whole.isSame(as: other.whole), one.words == nil || one.words != other.words else { continue }
                let over = first.cut(to: second)
                if over.shows() { found.append("\(name(of: one)) lies over \(name(of: other)) by \(over.width.short) × \(over.height.short)") }
            }
        }
        return found
    }

    /// Whether something drawn later hides it.
    private func isCovered(_ piece: Piece) -> Bool {
        fills.contains { $0.isSolid && $0.turn > piece.turn && $0.scrollers == piece.scrollers && $0.box.holds(piece.shown, slack: 2) }
    }

    private func name(of piece: Piece) -> String {
        let near = names.filter { $0.box.contains(piece.whole.middle) }
            .min { abs($0.box.area - piece.whole.area) < abs($1.box.area - piece.whole.area) }
        let kind = piece.isText ? "" : "the icon of "
        guard let words = piece.words ?? near?.words else { return "\(piece.isText ? "a text" : "an icon") at \(piece.whole.left.short), \(piece.whole.top.short)" }
        return "\(kind)“\(words.replacing(/\s+/, with: " ").prefix(60))”"
    }
}

/// A box on the screen, in points; one without an end where nothing cuts it.
private struct Box: Equatable {
    let left, top, right, bottom: CGFloat

    static let everywhere = Box(left: -.infinity, top: -.infinity, right: .infinity, bottom: .infinity)

    var width: CGFloat { right - left }
    var height: CGFloat { bottom - top }
    var area: CGFloat { width * height }
    var middle: CGPoint { CGPoint(x: (left + right) / 2, y: (top + bottom) / 2) }

    func cut(to other: Box) -> Box {
        Box(left: max(left, other.left), top: max(top, other.top), right: min(right, other.right), bottom: min(bottom, other.bottom))
    }

    func shows(_ slack: CGFloat = 1) -> Bool { width > slack && height > slack }
    func contains(_ point: CGPoint) -> Bool { left <= point.x && point.x <= right && top <= point.y && point.y <= bottom }
    func holds(_ other: Box, slack: CGFloat) -> Bool {
        left <= other.left + slack && top <= other.top + slack && right >= other.right - slack && bottom >= other.bottom - slack
    }

    func isSame(as other: Box) -> Bool { holds(other, slack: 3) && other.holds(self, slack: 3) }
}

private extension UILabel {
    /// Whether it is what an empty field says, on one line by the system's design.
    var isHint: Bool { sequence(first: self as UIView, next: \.superview).contains { $0 is UITextInput } }

    /// Whether not all of its text shows.
    var endsEarly: Bool {
        let room = CGRect(x: 0, y: 0, width: bounds.width + 1, height: .greatestFiniteMagnitude)
        return textRect(forBounds: room, limitedToNumberOfLines: 0).height > bounds.height + 1
    }
}

private extension Box {
    init(_ rect: CGRect) { self.init(left: rect.minX, top: rect.minY, right: rect.maxX, bottom: rect.maxY) }
}

private extension CGFloat {
    // app-format-ok: a check's own printout
    var short: String { Double(self).formatted(.number.precision(.fractionLength(1)).grouping(.never)) }
}
#endif
