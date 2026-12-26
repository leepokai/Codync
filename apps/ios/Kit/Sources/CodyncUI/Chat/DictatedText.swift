import CodyncSpeech
import Foundation

/// The message box while on-device speech writes into it: the user's own text, and between it the words heard so far.
/// Each time the words change they take the earlier ones' place, and what the user typed meanwhile stays; without the
/// words, the box is only what the user wrote.
struct DictatedText {
    /// The user's text before the words: the draft dictation started after.
    private var head: [Character]
    /// What the user typed after the words started.
    private var tail: [Character] = []
    /// The words, with the space before them.
    private var words: [Character] = []

    init(after draft: String) { head = Array(draft) }

    /// The box with `words` in place of the ones heard before.
    mutating func heard(_ words: String, in box: String) -> String {
        keepTyped(in: box)
        let draft = String(head)
        let joined = draft.joined(with: words)
        // A blank draft goes as its first words come.
        if !joined.hasPrefix(draft) { head = [] }
        self.words = Array(joined.dropFirst(head.count))
        return joined + String(tail)
    }

    /// The box without the words: the draft from before, and what the user typed meanwhile.
    func discarded(from box: String) -> String {
        var typed = self
        typed.keepTyped(in: box)
        let head = String(typed.head), tail = String(typed.tail)
        if tail.first?.isWhitespace == true, head.last?.isWhitespace == false { return head + tail }
        return head.joined(with: String(tail.drop(while: \.isWhitespace)))
    }

    /// Takes in what the user changed since the words last did: all around the words while those stand whole in the box, else
    /// one stretch of it, replaced by another. Typed into the words, it goes after them, where the next words don't write
    /// over it.
    private mutating func keepTyped(in box: String) {
        let old = head + words + tail, new = Array(box)
        guard old != new else { return }
        if let at = wordsStart(in: new) {
            head = Array(new[..<at])
            tail = Array(new[(at + words.count)...])
            return
        }
        let (start, same) = Self.shared(old, new)
        let end = old.count - same, typed = new[start..<(new.count - same)]
        let afterWords = head.count + words.count
        let isDraft = start < head.count || end <= head.count
        tail.replaceSubrange(max(start - afterWords, 0)..<max(end - afterWords, 0), with: isDraft ? [] : typed)
        head.replaceSubrange(min(start, head.count)..<min(end, head.count), with: isDraft ? typed : [])
    }

    /// Where the words stand whole in the box `new`, or nil. The user's own text may hold the same words: theirs is the
    /// place with the most of it around, and at least half, or the box holds another text.
    private func wordsStart(in new: [Character]) -> Int? {
        guard !words.isEmpty, new.count >= words.count else { return nil }
        func kept(_ own: [Character], _ now: ArraySlice<Character>) -> Int {
            let (start, end) = Self.shared(own, Array(now))
            return start + end
        }
        var place: (at: Int, own: Int)?
        for at in 0...(new.count - words.count) where new[at...].starts(with: words) {
            let own = kept(head, new[..<at]) + kept(tail, new[(at + words.count)...])
            if own > place?.own ?? -1 { place = (at, own) }
        }
        guard let place, place.own * 2 >= head.count + tail.count else { return nil }
        return place.at
    }

    /// How many characters `a` and `b` have in common at their start, and then at their end.
    private static func shared(_ a: [Character], _ b: [Character]) -> (start: Int, end: Int) {
        let start = zip(a, b).prefix { $0 == $1 }.count
        return (start, zip(a.dropFirst(start).reversed(), b.dropFirst(start).reversed()).prefix { $0 == $1 }.count)
    }
}
