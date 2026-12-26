import Foundation

/// What a recognizer reports: a draft, which the next result replaces, or final words, which stay.
public struct SpeechResult: Equatable, Sendable {
    public let text: String
    public let isFinal: Bool

    public init(text: String, isFinal: Bool) {
        self.text = text
        self.isFinal = isFinal
    }
}

/// One recognition's words so far.
struct Transcript {
    private var settled = ""
    private var draft = ""

    mutating func heard(_ result: SpeechResult) {
        if result.isFinal {
            settled += result.text
            draft = ""
        } else {
            draft = result.text
        }
    }

    /// Empty until there's a word: a recognizer can close silence with a lone 。
    var text: String {
        let text = (settled + draft).trimmingCharacters(in: .whitespacesAndNewlines)
        return text.spokenLength == 0 ? "" : text
    }
}

extension String {
    /// Its letters and digits: punctuation comes without a word being said.
    var spokenLength: Int { count { $0.isLetter || $0.isNumber } }

    /// `said` after this text, with one space between.
    public func joined(with said: String) -> String {
        if trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return said }
        if said.isEmpty { return self }
        return last?.isWhitespace == true ? self + said : self + " " + said
    }

    /// This text going on with `said` in the same sentence: one space between, but none beside Chinese or Japanese, where
    /// the recognizers write none either.
    func continued(with said: String) -> String {
        guard let end = last, let start = said.first, end.isUnspaced || start.isUnspaced else { return joined(with: said) }
        return self + said
    }
}

extension Character {
    /// Chinese or Japanese, or their punctuation.
    fileprivate var isUnspaced: Bool {
        ("\u{2E80}"..."\u{9FFF}").contains(self) || ("\u{FF00}"..."\u{FFEF}").contains(self)
    }
}
