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
        guard case .selection(let range) = selection?.indices, range.isEmpty, range.upperBound <= text.endIndex else { return nil }
        return text.distance(from: text.startIndex, to: range.lowerBound)
    }

    mutating func replace(with replacement: String) {
        // iOS 18 converts the old selection to UTF-16 offsets during the next field
        // update. Clearing or shortening text without clearing its indices can trap.
        selection = nil
        text = replacement
    }

    /// Where typing goes while nothing is selected; the end of the text before the field reports a selection.
    var caret: String.Index? {
        guard let selection else { return text.endIndex }
        guard case .selection(let range) = selection.indices, range.isEmpty, range.upperBound <= text.endIndex else { return nil }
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
        let range = if case .selection(let range) = selection?.indices,
                       range.upperBound <= text.endIndex {
            range
        } else {
            text.endIndex..<text.endIndex
        }
        // A newline after a lone carriage return forms one Character; count scalars.
        let offset = text.unicodeScalars.distance(from: text.startIndex, to: range.lowerBound)
        var replacement = text
        replacement.replaceSubrange(range, with: "\n")
        replace(with: replacement)
        selection = TextSelection(insertionPoint: text.unicodeScalars.index(text.startIndex, offsetBy: offset + 1))
    }
}
