import Foundation
import Testing
@testable import CodyncKit

@Test func theListSaysWhoWroteTheLastMessageInTheAppsLanguage() throws {
    func line(_ json: String) throws -> String? {
        try JSONDecoder().decode(Bot.self, from: Data(json.utf8)).lastLine { $0 == "You: {text}" ? "你：{text}" : $0 }
    }
    #expect(try line(#"{"id":"b","lastMessage":"You: Fix {text}","lastMine":true}"#) == "你：Fix {text}")
    #expect(try line(#"{"id":"b","lastMessage":"You: hi"}"#) == "You: hi", "a bot's own words")
    #expect(try line(#"{"id":"b"}"#) == nil)
}

@Test func rosterPreviewsReadFormattedRepliesWithoutMarkdownMarkers() {
    #expect(MessagePreview.text("算好了：**123 × 45 = 5,535** ✅\nDetails") == "算好了：123 × 45 = 5,535 ✅")
    #expect(MessagePreview.text("\n  > **Ready**: `my_file.ts`\r\nMore") == "Ready: my_file.ts")
    #expect(MessagePreview.text("### Release notes") == "Release notes")
    #expect(MessagePreview.text("  \n\t") == "")
    #expect(MessagePreview.text("2 * 3 = 6; my_file.ts") == "2 * 3 = 6; my_file.ts")
}
