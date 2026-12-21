import CodyncKit
import SwiftUI

/// Text and its selection travel together when the composer replaces a draft.
struct ComposerText {
    var text = ""
    var selection: TextSelection?
    /// Backspace at the end of a command's `/<name>` (a capsule, `CommandCapsules`) after the field held
    /// `old` takes the whole word, as the desktop's capsule goes. Returns where the command stood.
    @discardableResult
    mutating func edited(from old: String, commands: [SlashCommand]) -> AnalyticsEvent.ChipPlace? {
        guard let (rest, caret) = SlashCommands.wholeCommandDeleted(old: old, new: text, caret: editCaret, commands: commands,
                                                                     later: true) else { return nil }
        replace(with: rest)
        selection = TextSelection(insertionPoint: rest.index(rest.startIndex, offsetBy: caret))
        return caret == 0 ? .start : .text
    }

    /// Where the field put the caret, in characters, when it reports one with nothing selected.
    private var editCaret: Int? {
        guard let range = selectedRange, range.isEmpty else { return nil }
        return text.distance(from: text.startIndex, to: range.lowerBound)
    }

    /// The field's selection as a range of `text`, nil when its indices don't fall on `text`'s characters: the field
    /// can hand back UTF-16 indices of an older, longer text, which pass a plain `<= endIndex` check and then trap when
    /// used on CJK or emoji text.
    private var selectedRange: Range<String.Index>? {
        guard case .selection(let range) = selection?.indices,
              let lower = text.position(of: range.lowerBound), let upper = text.position(of: range.upperBound),
              lower <= upper else { return nil }
        return lower..<upper
    }

    mutating func replace(with replacement: String) {
        // iOS 18 converts the old selection to UTF-16 offsets during the next field
        // update. Clearing or shortening text without clearing its indices can trap.
        selection = nil
        text = replacement
    }

    /// Where typing goes while nothing is selected; the end of the text before the field reports a selection.
    var caret: String.Index? {
        guard selection != nil else { return text.endIndex }
        guard let range = selectedRange, range.isEmpty else { return nil }
        return range.lowerBound
    }

    /// The `/` being typed at the caret.
    var slashTrigger: SlashTrigger? { caret.flatMap { SlashTrigger(text, caret: $0) } }

    /// Puts `/<name> ` in place of the trigger's `/partial`, the caret after it.
    mutating func fill(_ name: String, at trigger: SlashTrigger) {
        let (filled, caret) = trigger.fill(name, in: text)
        replace(with: filled)
        selection = TextSelection(insertionPoint: caret)
    }

    mutating func insertNewline() {
        guard !text.isEmpty else { return }
        let range = selectedRange ?? text.endIndex..<text.endIndex
        // A newline after a lone carriage return forms one Character; count scalars.
        let offset = text.unicodeScalars.distance(from: text.startIndex, to: range.lowerBound)
        var replacement = text
        replacement.replaceSubrange(range, with: "\n")
        replace(with: replacement)
        selection = TextSelection(insertionPoint: text.unicodeScalars.index(text.startIndex, offsetBy: offset + 1))
    }
}

private extension String {
    /// `index` as a character position of this string, or nil when it isn't one. The index may come from another
    /// string and be in either UTF-8 or UTF-16 (a bridged string's), and every standard conversion
    /// (`String.Index(_:within:)`, `utf16Offset(in:)`) traps when it lies past this string's end in its own encoding.
    /// Padding to at least `utf8.count` UTF-16 units keeps that conversion in bounds whatever the encoding; the
    /// prefix it reads is this string's own, so the offset is right.
    func position(of index: Index) -> Index? {
        guard index <= endIndex else { return nil }
        let offset = index.utf16Offset(in: self + String(repeating: " ", count: utf8.count))
        guard offset <= utf16.count else { return nil }
        return Index(Index(utf16Offset: offset, in: self), within: self)
    }
}
