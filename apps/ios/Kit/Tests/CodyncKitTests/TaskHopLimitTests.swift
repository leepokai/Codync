import Foundation
import Testing
@testable import CodyncKit

@Suite struct TaskHopLimitTests {
    private func bot(_ fields: String) throws -> Bot {
        try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Bot","rev":1\#(fields)}"#.utf8))
    }

    @Test func missingIsUnsupportedAndNullIsUnlimited() throws {
        #expect(try bot("").maxTaskHops == nil)
        let unlimited = try bot(#", "maxTaskHops":null"#)
        #expect(unlimited.maxTaskHops == .unlimited)
        let encoded = try JSONEncoder().encode(BotDraft(unlimited))
        let fields = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        #expect(fields["maxTaskHops"] is NSNull)
        let old = try JSONEncoder().encode(BotDraft(bot("")))
        #expect((try JSONSerialization.jsonObject(with: old) as? [String: Any])?["maxTaskHops"] == nil)
    }

    @Test func customCountsSurviveTheMirrorAndDraft() throws {
        for count in [1, 8, 256, Int(UInt32.max)] {
            let original = try bot(#", "maxTaskHops":\#(count)"#)
            let mirrored = try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(original))
            #expect(mirrored.maxTaskHops == .count(count))
            #expect(BotDraft(mirrored).maxTaskHops == .count(count))
        }
    }
}
