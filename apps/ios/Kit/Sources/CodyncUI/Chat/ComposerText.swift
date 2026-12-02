import CodyncKit
import SwiftUI

/// Text and its selection travel together when the composer replaces a draft.
struct ComposerText {
    var text = ""
    var selection: TextSelection?
    /// A picked (or typed out) skill's `/<id>`, shown as one chip before the field; `text` then holds `chipMark` and the words
    /// after the command's space.
    private(set) var chip: SlashCommand?

    /// A zero-width space before the words after a chip: the soft keyboard's Backspace at their start deletes it, which
    /// takes the chip away (a field reports no Backspace on nothing). Never part of the draft.
    static let chipMark = "\u{200B}"

    /// The draft, the text that is sent: `/<name> words` while a chip leads, else the field's text.
    var draft: String { chip.map { "/\($0.name) " + text.replacing(Self.chipMark, with: "") } ?? text }

    /// Puts `draft` in the box, its leading command and space (one of `commands`) as the chip.
    mutating func show(_ draft: String, commands: [SlashCommand]) {
        let found = SlashCommands.draftChip(draft, commands: commands)
        chip = found?.command
        replace(with: found.map { Self.chipMark + $0.rest } ?? draft)
    }

    /// What typing did to the field (it held `old`): the chip's mark deleted takes the chip away (the words stay); text
    /// typed in front of the mark goes after it; a skill's whole `/<id>` and its space typed out become its chip; Backspace
    /// at the end of a later `/<id>` takes the whole word. Returns where a skill it took out stood.
    @discardableResult
    mutating func edited(from old: String, commands: [SlashCommand]) -> AnalyticsEvent.ChipPlace? {
        if chip == nil, SlashCommands.draftChip(text, commands: commands) != nil {
            show(text, commands: commands)
            return nil
        }
        if chip != nil, !text.hasPrefix(Self.chipMark) {
            if text.contains(Self.chipMark) {
                replace(with: Self.chipMark + text.replacing(Self.chipMark, with: ""))
                return nil
            }
            chip = nil
            return .start
        }
        let skills = Set(commands.filter(\.isSkill).map(\.name))
        guard let (rest, caret) = SlashCommands.wholeSkillDeleted(old: old, new: text, skills: skills) else { return nil }
        replace(with: rest)
        selection = TextSelection(insertionPoint: rest.index(rest.startIndex, offsetBy: caret))
        return caret == 0 ? .start : .text
    }

    /// The caret never rests in front of the chip's mark, where Backspace would have nothing to delete.
    mutating func keepCaretAfterChipMark() {
        guard chip != nil, text.hasPrefix(Self.chipMark),
              case .selection(let range) = selection?.indices, range.lowerBound == text.startIndex else { return }
        let after = text.index(after: text.startIndex)
        selection = TextSelection(range: after..<max(after, range.upperBound))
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
