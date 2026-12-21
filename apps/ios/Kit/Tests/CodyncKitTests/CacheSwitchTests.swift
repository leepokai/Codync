import Foundation
import Testing
@testable import CodyncKit

private func bot(_ extra: String) throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Ada","backend":"claude","cwd":"/tmp"\#(extra)}"#.utf8))
}

private func sent(_ draft: BotDraft) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
}

struct CacheSwitchTests {
    @Test func theCacheSettingsReadWhetherPresentNullOrAbsent() throws {
        let set = try bot(#","idleCompaction":false,"idleCompactionFrom":"agent","idleCompactionVia":"/compact","cacheWarming":true,"cacheWarmingFrom":"agent""#)
        #expect(set.idleCompaction == false)
        #expect(set.idleCompactionFrom == .agent)
        #expect(set.idleCompactionVia == "/compact")
        #expect(set.cacheWarming == true)
        #expect(set.cacheWarmingFrom == .agent)

        let null = try bot(#","idleCompaction":null,"idleCompactionFrom":null,"idleCompactionVia":null,"cacheWarming":null,"cacheWarmingFrom":null"#)
        #expect(null.idleCompaction == nil && null.idleCompactionFrom == nil && null.idleCompactionVia == nil)
        #expect(null.cacheWarming == nil && null.cacheWarmingFrom == nil)

        let older = try bot("")
        #expect(older.idleCompaction == nil && older.idleCompactionFrom == nil, "an older host")
        #expect(older.cacheWarming == nil && older.cacheWarmingFrom == nil, "an older host")

        let newer = try bot(#","idleCompaction":true,"idleCompactionFrom":"project","cacheWarming":"maybe""#)
        #expect(newer.idleCompaction == true)
        #expect(newer.idleCompactionFrom == nil, "a source this app doesn't know")
        #expect(newer.cacheWarming == nil, "a value that doesn't decode leaves the bot usable")
    }

    @Test func theMenuShowsEachSwitchOnlyWhereTheHostOffersIt() throws {
        let both = try bot(#","compaction":"off","idleCompaction":true,"idleCompactionVia":"/compact","cacheWarming":false"#)
        #expect(BotDraft(both).cacheSwitches(of: both) == [
            CacheSwitch(kind: .idleCompaction, on: true, fromAgent: false, via: "/compact"),
            CacheSwitch(kind: .cacheWarming, on: false, fromAgent: false),
        ])

        let cacheOnly = try bot(#","cacheWarming":true"#)
        #expect(BotDraft(cacheOnly).cacheSwitches(of: cacheOnly) == [CacheSwitch(kind: .cacheWarming, on: true, fromAgent: false)],
                "no compaction: only the cache row")

        let unknown = try bot(#","cacheWarming":null,"cacheWarmingFrom":"agent""#)
        #expect(BotDraft(unknown).cacheSwitches(of: unknown) == [CacheSwitch(kind: .cacheWarming, on: false, fromAgent: true)],
                "an unknown state shows, off and read-only")

        let none = try bot(#","compaction":"off""#)
        #expect(BotDraft(none).cacheSwitches(of: none).isEmpty, "an older host or an agent without them")
    }

    @Test func aSwitchTheAgentsConfigDecidesIsShownNotChangedOrSent() throws {
        let owned = try bot(#","compaction":"off","idleCompaction":false,"idleCompactionFrom":"agent","cacheWarming":true,"cacheWarmingFrom":"agent""#)
        let switches = BotDraft(owned).cacheSwitches(of: owned)
        #expect(switches.map(\.fromAgent) == [true, true])
        #expect(switches.map(\.on) == [false, true])
        #expect(switches.map(\.detail) == ["From your agent's settings", "From your agent's settings"])

        var draft = BotDraft(owned)
        draft.name = "Renamed"
        let body = try sent(draft)
        #expect(body["idleCompaction"] == nil, "an unrelated save never sends the agent's value back as Codync's")
        #expect(body["cacheWarming"] == nil)
    }

    @Test func compactWhileIdleSaysWhatRuns() throws {
        let said = { (fields: String) throws -> String in
            let saved = try bot(#","compaction":"off","cacheWarming":false"# + fields)
            return try #require(BotDraft(saved).cacheSwitches(of: saved).first { $0.kind == .idleCompaction }).detail
        }
        #expect(try said(#","idleCompaction":true,"idleCompactionVia":"/compact""#) == "On · Codync runs {agent}'s own {command}")
        #expect(try said(#","idleCompaction":true,"idleCompactionVia":null"#) == "On · a new session with a summary")
        #expect(try said(#","idleCompaction":false,"idleCompactionVia":"/compact""#) == "Off")
        #expect(try said(#","idleCompaction":true,"idleCompactionFrom":"agent","idleCompactionVia":"/compact""#) == "From your agent's settings")
        let row = CacheSwitch(kind: .idleCompaction, on: true, fromAgent: false, via: "/compress")
        #expect(L10n.fill(row.detail, ["agent": "Qwen Code", "command": row.via ?? ""]) == "On · Codync runs Qwen Code's own /compress",
                "the command the agent lists")
    }

    @Test func turningASwitchSendsItAndShowsItBeforeTheHostAnswers() throws {
        let saved = try bot(#","compaction":"off","idleCompaction":true,"cacheWarming":false"#)
        var draft = BotDraft(saved)
        draft.set(.idleCompaction, false)
        draft.set(.cacheWarming, true)
        #expect(draft.cacheSwitches(of: saved).map(\.on) == [false, true])
        let body = try sent(draft)
        #expect(body["idleCompaction"] as? Bool == false)
        #expect(body["cacheWarming"] as? Bool == true)
        #expect(try sent(BotDraft())["idleCompaction"] == nil, "a new bot takes the host's default")

        // A change made elsewhere comes through unless this form changed it too.
        let base = BotDraft(saved)
        let fresh = BotDraft(try bot(#","compaction":"off","idleCompaction":false,"cacheWarming":true"#))
        #expect(base.rebased(from: base, onto: fresh).idleCompaction == false)
        #expect(base.rebased(from: base, onto: fresh).cacheWarming == true)
        var edited = base
        edited.cacheWarming = true
        let kept = edited.rebased(from: base, onto: BotDraft(try bot(#","compaction":"off","idleCompaction":false,"cacheWarming":false"#)))
        #expect(kept.cacheWarming == true, "the change made here stays")
        #expect(kept.idleCompaction == false, "the one made elsewhere comes through")
    }
}
