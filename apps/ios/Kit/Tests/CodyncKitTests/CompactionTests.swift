import Foundation
import Testing
@testable import CodyncKit

private func bot(_ extra: String) throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Ada","backend":"claude","cwd":"/tmp"\#(extra)}"#.utf8))
}

@Test func compactionReadsEachWireValue() throws {
    #expect(try bot(#","compaction":"early""#).compaction == .early)
    #expect(try bot(#","compaction":"proactive""#).compaction == .proactive)
    #expect(try bot(#","compaction":"nearLimit""#).compaction == .nearLimit)
    #expect(try bot(#","compaction":"off""#).compaction == .off)
    #expect(try bot(#","compaction":120000"#).compaction == .tokens(120_000))
    #expect(try bot(#","compaction":"later""#).compaction == .off, "a newer host's value reads as the default, Auto")
    #expect(try bot(#","compaction":null"#).compaction == nil, "no setting where Codync can't summarize")
    #expect(try bot("").compaction == nil, "an older host")

    let sized = try bot(#","compaction":"early","compactionTokens":{"min":50000,"max":260000,"step":10000,"presets":[100000,200000]}"#)
    #expect(sized.compactionTokens == TokenRange(min: 50_000, max: 260_000, step: 10_000, presets: [100_000, 200_000]))
    #expect(try bot(#","compaction":"early","compactionTokens":null"#).compactionTokens == nil, "window not known yet")
    #expect(try bot(#","compaction":"off","agentCompactSize":400000"#).agentCompactSize == 400_000)
    #expect(try bot(#","compaction":"off""#).agentCompactSize == nil, "the agent's own size isn't known")
    #expect(try bot(#","context":{"used":160000,"size":200000}"#).context?.percent == 80)
    #expect(try bot(#","context":{"used":0,"size":200000}"#).context?.percent == nil, "no percentage from a zero reading")
    #expect(try bot("").context == nil, "an older host")
}

@Test func theDraftSendsCompactionOnlyWhereTheHostOffersIt() throws {
    func sent(_ draft: BotDraft) throws -> [String: Any] {
        try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
    }
    var draft = BotDraft(try bot(#","compaction":"early""#))
    draft.compaction = .tokens(300_000)
    #expect(try sent(draft)["compaction"] as? Int == 300_000)
    draft.compaction = .proactive
    #expect(try sent(draft)["compaction"] as? String == "proactive")
    draft.compaction = .nearLimit
    #expect(try sent(draft)["compaction"] as? String == "nearLimit")
    #expect(try sent(BotDraft(try bot("")))["compaction"] == nil, "nothing to send to a host without it")
    #expect(try sent(BotDraft())["compaction"] == nil, "a new bot takes the host's default")

    // A change made elsewhere comes through unless this form changed it too.
    let base = BotDraft(try bot(#","compaction":"early""#))
    let fresh = BotDraft(try bot(#","compaction":"off""#))
    #expect(base.rebased(from: base, onto: fresh).compaction == .off)
    #expect(draft.rebased(from: base, onto: fresh).compaction == .nearLimit)
}

@Test func aTypedSizeFitsTheWindow() {
    let range = TokenRange(min: 50_000, max: 960_000, step: 10_000)
    #expect([354_000, 355_000, 10_000, 5_000_000].map(range.fit) == [350_000, 360_000, 50_000, 960_000])
    #expect(TokenRange.typed("350") == 350_000)
    #expect(TokenRange.typed("350k") == 350_000)
    #expect(TokenRange.typed(" 1.5K ") == 1_500)
    for bad in ["abc", "", "0", "-5", "1e300", "nan"] {
        #expect(TokenRange.typed(bad) == nil, "\(bad)")
    }
}

@Test func aModelPanelShowsTheChoiceShortAndItsMenuInFull() {
    #expect(CompactionThreshold.tokens(350_000).value(own: nil) == CompactionText("350K", verbatim: true))
    #expect(CompactionThreshold.off.value(own: 400_000) == CompactionText("400K", verbatim: true), "Auto shows the agent's own size")
    #expect(CompactionThreshold.off.value(own: nil) == CompactionText("Auto"))
    #expect(CompactionThreshold.nearLimit.value(own: 400_000) == CompactionText("Near the limit"))
    #expect(CompactionThreshold.off.label(own: 400_000) == CompactionText("Default", own: "400K"))
    #expect(CompactionThreshold.off.label(own: nil) == CompactionText("Auto (default)"))
    #expect(CompactionThreshold.early.label(own: nil) == CompactionText("Early"))
    #expect(CompactionThreshold.proactive.label(own: nil) == CompactionText("Proactive"))
    #expect(CompactionThreshold.tokens(120_000).label(own: 400_000) == CompactionText("120K", verbatim: true))
}
