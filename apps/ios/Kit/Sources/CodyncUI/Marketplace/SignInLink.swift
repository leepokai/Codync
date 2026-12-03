import Foundation

/// The sign-in link a setup terminal printed last, for its Copy link button: a hyperlink's target when the agent
/// marks one (OSC 8), else the last http(s) address in the text, its lines joined when the agent broke a long
/// address over several (a narrow phone terminal). `output` is the terminal's raw output.
enum SignInLink {
    static func find(in output: String) -> String? {
        if let marked = output.matches(of: #/\u{1B}\]8;[^;\u{07}\u{1B}]*;(https?:\/\/[^\u{07}\u{1B}]+)(?:\u{07}|\u{1B}\\)/#).last {
            return String(marked.output.1)
        }
        let lines = plain(output).split(separator: "\n", omittingEmptySubsequences: false)
        guard let at = lines.lastIndex(where: { $0.contains("http://") || $0.contains("https://") }) else { return nil }
        let line = lines[at]
        let start = line.range(of: "https://")?.lowerBound ?? line.range(of: "http://")!.lowerBound
        let rest = line[start...].reversed().drop { $0 == " " }.reversed()
        var link = String(line[start...].prefix { urlCharacter($0) })
        // ponytail: a following line made only of address characters continues it; one that happens to be (a bare
        // word) would be glued on too. Agents print the address alone, with a blank line or a prompt after it.
        if link.count == rest.count {
            for next in lines[(at + 1)...] {
                let piece = next.trimmingCharacters(in: .whitespaces)
                guard !piece.isEmpty, piece.allSatisfy(urlCharacter) else { break }
                link += piece
                if next.count < line.count { break }
            }
        }
        return link.count > "https://".count ? link : nil
    }

    /// `output` without escape sequences, carriage returns as line breaks.
    private static func plain(_ output: String) -> String {
        output
            .replacing(#/\u{1B}\][^\u{07}\u{1B}]*(?:\u{07}|\u{1B}\\)/#, with: "")
            .replacing(#/\u{1B}\[[0-?]*[ -\/]*[@-~]/#, with: "")
            .replacing(#/\u{1B}./#, with: "")
            .replacing("\r\n", with: "\n")
            .replacing("\r", with: "\n")
    }

    private static func urlCharacter(_ c: Character) -> Bool {
        c.isASCII && (c.isLetter || c.isNumber || "-._~:/?#[]@!$&'()*+,;=%".contains(c))
    }
}
