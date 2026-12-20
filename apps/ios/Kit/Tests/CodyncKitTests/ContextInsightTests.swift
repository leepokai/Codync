import Foundation
import Testing
@testable import CodyncKit

@Suite struct ContextInsightTests {
    @Test func aBotCarriesTheSlimHeadFromTheHost() throws {
        let bot = try JSONDecoder().decode(Bot.self, from: Data(#"""
            {"id":"b","context":{"used":176000,"size":200000},
             "lastTurn":{"at":1,"inputTokens":10,"cachedReadTokens":80,"cachedWriteTokens":10,"outputTokens":4,"cache":"read","hitRate":0.8},
             "cacheTtl":{"warmFor":5,"coldAfter":60,"source":"claude"}}
            """#.utf8))
        #expect(bot.context?.percent == 88)
        #expect(bot.lastTurn?.cache == "read")
        #expect(bot.lastTurn?.hitRate == 0.8)
        #expect(bot.cacheTtl?.warmFor == 5)
    }

    @Test func aHostOlderThanTheHeadSendsNone() throws {
        let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b"}"#.utf8))
        #expect(bot.context == nil)
        #expect(bot.lastTurn == nil)
        #expect(bot.cacheTtl == nil)
    }

    @Test func aContextSheetDecodesTheDetailTheHostFolds() throws {
        let insight = try JSONDecoder().decode(SessionContext.self, from: Data(#"""
            {"occupancy":{"used":10,"size":100},"lastTurn":{"cache":"cold"},"sessionHitRate":0.5,
             "ttl":{"warmFor":null,"coldAfter":null,"source":null},"compactions":2,"snapshotBytes":40,
             "rebasePending":true,"cache":"cold",
             "series":[{"at":1,"used":10,"size":100}],
             "events":[{"at":2,"kind":"compaction","usedBefore":80,"sizeBefore":100,"usedAfter":10,"sizeAfter":100}],
             "files":[{"path":"a.rs","read":1,"written":0,"searched":0,"added":0,"removed":0,"incomplete":false}],
             "commands":[{"title":"ls","status":"completed","command":"ls","durationMs":12,"incomplete":false,"at":3}],
             "family":[{"id":"b","kind":"chat","name":"Ada","context":{"used":10,"size":100}}]}
            """#.utf8))
        #expect(insight.occupancy?.percent == 10)
        #expect(insight.lastTurn?.cacheLine == "Cache cold")
        #expect(insight.series.count == 1)
        #expect(insight.events.first?.kind == "compaction")
        #expect(insight.files.first?.path == "a.rs")
        #expect(insight.commands.first?.durationMs == 12)
        #expect(insight.family.first?.name == "Ada")
        #expect(insight.rebasePending)
    }

    @Test func usageTotalsDecodeADayWithoutBilledInput() throws {
        let insight = try JSONDecoder().decode(UsageInsight.self, from: Data(#"""
            {"days":7,"turns":2,"knownTurns":2,"cachedReadTokens":80,"cachedWriteTokens":10,"inputTokens":10,
             "outputTokens":4,"billedInput":100,"hitRate":0.8,
             "byDay":[{"day":1,"turns":2,"cachedReadTokens":80,"cachedWriteTokens":10,"inputTokens":10,"outputTokens":4}]}
            """#.utf8))
        #expect(insight.hitRate == 0.8)
        #expect(insight.byDay.first?.billedInput == 100)
        #expect(insight.billedLine == "100")
    }
}
