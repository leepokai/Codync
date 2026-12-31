import CodyncKit
import Testing

/// The same cases as Android's `OneLineTest`.
struct OneLineTests {
    @Test(arguments: [
        ("Sprint planning", "Sprint planning"),
        ("Sprint\nplanning", "Sprint planning"),
        ("\r\nSprint\r\n\r\nplanning\n", "Sprint planning"),
        ("Sprint\u{2028}planning", "Sprint planning"),
        ("\n", ""),
        ("", ""),
    ])
    func lineBreaksBecomeSpaces(text: String, line: String) {
        #expect(OneLine.text(text) == line)
    }

    @Test(arguments: [("Sprint", "Sprint\n"), ("Sprint planning", "Sprint\n planning"), ("", "\n")])
    func aReturnTypedInEndsTheTyping(old: String, new: String) {
        #expect(OneLine.edited(old, to: new) == nil)
    }

    @Test(arguments: [
        ("Sprint", "Sprint ", "Sprint "),
        ("Sprint", "Sprin", "Sprin"),
        ("Sprint", "Sprint", "Sprint"),
        ("Sprint", "Sprint planning\nfor May\n", "Sprint planning for May"),
        ("", "Sprint\nplanning", "Sprint planning"),
    ])
    func anyOtherEditStaysOnOneLine(old: String, new: String, kept: String) {
        #expect(OneLine.edited(old, to: new) == kept)
    }
}
