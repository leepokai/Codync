import Foundation

/// Terminal output read as text: escapes (colors, cursor moves, titles) taken out.
public enum TermText {
    public static func plain(_ raw: String) -> String {
        let stripped = raw.replacing(/\x1b\[[0-9;?]*[ -\/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>]/, with: "")
        // A carriage return draws the line again from its start: keep what is drawn last. Read by scalar: a Character
        // holds "\r\n" whole, so it would never split there.
        return stripped.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false)
            .map { line in
                line.split(separator: "\r").map { String(String.UnicodeScalarView($0)) }
                    .last { !$0.trimmingCharacters(in: .whitespaces).isEmpty } ?? ""
            }
            .joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The last line with words on it, besides the `$ command` an install starts with: a spinner's frame says nothing.
    public static func lastLine(_ raw: String) -> String {
        let lines = plain(raw).split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        return lines.last { line in !line.hasPrefix("$ ") && line.unicodeScalars.contains { CharacterSet.letters.contains($0) } } ?? ""
    }
}
