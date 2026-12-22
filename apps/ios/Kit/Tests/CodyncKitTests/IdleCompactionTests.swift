import Foundation
import Testing
@testable import CodyncKit

private func bot(_ extra: String) throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Ada","backend":"codex","cwd":"/tmp","idleCompaction":true\#(extra)}"#.utf8))
}

private func sent(_ draft: BotDraft) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
}

/// Codex's: sure for half an hour, surely gone after a day.
private let advice = #"""
    ,"idleCompactionAdvice":{
        "time":{"text":"25 minutes","reason":"GPT keeps its cache for at least 30 minutes.","past":[{"minutes":31,"note":"Maybe"},{"minutes":1440,"note":"Gone"}]},
        "size":{"tokens":100000,"reason":"From this size on, a summary costs less than reading the chat again.","under":{"tokens":100000,"note":"Too small"}},
        "minutes":{"min":5,"max":1440,"presets":[30,60,120]}}
    """#

struct IdleCompactionTests {
    @Test func theTimeAndSizeReadWhetherPresentNullOrAbsent() throws {
        let own = try bot(advice + #","idleCompactionAfter":120,"idleCompactionSize":200000"#)
        #expect(own.idleCompactionAfter == 120 && own.idleCompactionSize == 200_000)
        #expect(own.idleCompactionAdvice?.minutes == IdleAdvice.Minutes(min: 5, max: 1440, presets: [30, 60, 120]))
        let recommended = try bot(advice + #","idleCompactionAfter":null,"idleCompactionSize":null"#)
        #expect(recommended.idleCompactionAfter == nil && recommended.idleCompactionSize == nil)
        let older = try bot("")
        #expect(older.idleCompactionAdvice == nil && BotDraft(older).idleCompactionAfter == nil, "a host without them")
        #expect(try bot(#","idleCompactionAdvice":{"time":"soon"}"#).idleCompactionAdvice == nil, "one that doesn't decode leaves the bot usable")
    }

    @Test func aDraftSendsTheUsersOwnTheRecommendedAsNullAndNothingToAHostWithoutThem() throws {
        var draft = BotDraft(try bot(advice + #","idleCompactionAfter":120"#))
        #expect(try sent(draft)["idleCompactionAfter"] as? Int == 120)
        #expect(try sent(draft)["idleCompactionSize"] is NSNull)
        draft.idleCompactionAfter = .recommended
        draft.idleCompactionSize = .own(90_000)
        #expect(try sent(draft)["idleCompactionAfter"] is NSNull)
        #expect(try sent(draft)["idleCompactionSize"] as? Int == 90_000)
        for without in [BotDraft(try bot("")), BotDraft()] {
            #expect(try sent(without)["idleCompactionAfter"] == nil && sent(without)["idleCompactionSize"] == nil)
        }
    }

    @Test func aChangeMadeElsewhereComesThroughUnlessThisFormChangedItToo() throws {
        let base = BotDraft(try bot(advice + #","idleCompactionAfter":120,"idleCompactionSize":200000"#))
        let fresh = BotDraft(try bot(advice + #","idleCompactionAfter":240"#))
        var edited = base
        edited.idleCompactionSize = .own(90_000)
        let merged = edited.rebased(from: base, onto: fresh)
        #expect(merged.idleCompactionAfter == .own(240))
        #expect(merged.idleCompactionSize == .own(90_000))
    }

    @Test func aChoiceSaysItsNumberAndWhatItCosts() throws {
        let advice = try #require(try bot(advice).idleCompactionAdvice)
        #expect(advice.timeText(.recommended) == "Recommended · 25 minutes")
        #expect(advice.sizeText(.recommended) == "Recommended · 100K")
        #expect([30, 31, 1439, 1440].map { advice.timeText(.own($0)) }
            == ["30 minutes", "31 minutes · Maybe", "1439 minutes · Maybe", "24 hours · Gone"], "the last cost a time reaches")
        #expect([90_000, 100_000].map { advice.sizeText(.own($0)) } == ["90K · Too small", "100K"])
        #expect([1, 25, 60, 90, 120].map(IdleAdvice.label) == ["1 minute", "25 minutes", "1 hour", "90 minutes", "2 hours"])
        var unknown = advice
        unknown.size.tokens = nil
        #expect(unknown.sizeText(.recommended) == "Recommended", "while the size it follows waits for the window")
    }

    @Test func aTypedTimeIsHeldToWhatTheHostTakes() throws {
        let minutes = IdleAdvice.Minutes(min: 5, max: 1440, presets: [])
        #expect(["45", " 45.4 ", "1", "9999"].map(minutes.typed) == [45, 45, 5, 1440])
        for bad in ["0", "-5", "an hour", "", "1e300", "nan"] {
            #expect(minutes.typed(bad) == nil, "\(bad)")
        }
    }
}
