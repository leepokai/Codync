import Foundation
import Testing
@testable import CodyncKit

private func notice(_ data: String) throws -> Entry {
    let json = #"{"id":"e1","botId":"egan","seq":1,"rev":1,"createdAt":1,"updatedAt":1,"turn":0,"kind":"notice","data":\#(data)}"#
    return try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
}

private func link(_ more: String = "") throws -> ConversationLink {
    try #require(try notice(#"{"conversation":{"id":"c1","name":"Owen"\#(more)}}"#).conversationLink)
}

private func talk(waiting: Int = 0) throws -> Bot {
    let json = #"{"id":"c1","kind":"group","members":["egan"],"waiting":\#(waiting),"conversation":{"level":"auto","threads":[]}}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

@Test func aCapsuleSaysHowItsRoundStandsWaitingForTheUserWhereACardThereDoes() throws {
    func capsule(_ state: String, waiting: Int = 0) throws -> ConversationCapsule {
        try ConversationCapsule(link(#","state":"\#(state)""#), page: talk(waiting: waiting))
    }
    let words = try ["waiting", "answered", "passed", "failed", "done", "stopped", "a newer host's"].map { try capsule($0).state }
    #expect(words == ["Waiting", "Answered", "Nothing to add", "Failed", "Done", "Stopped", nil])
    #expect(try capsule("waiting").waiting)
    let card = try capsule("waiting", waiting: 1)
    #expect(card.state == "Waiting for you" && card.attention && !card.waiting)
    #expect(try capsule("answered", waiting: 1).state == "Answered", "over: the card is of a later round")
    #expect(try capsule("failed").failed && !capsule("stopped").failed)
}

@Test func aCapsuleSaysWhatItIsAboutAndOnlyALevelThatHolds() throws {
    let held = try ConversationCapsule(link(#","topic":"Friday launch","level":"ask","app":{"label":"Linear"}"#), page: nil)
    #expect([held.name, held.topic, held.app] == ["Owen", "Friday launch", "Linear"] && held.level == .ask)
    #expect(try ConversationCapsule(link(#","level":"allow""#), page: talk()).level == nil, "Allow is never written out")
}

@Test func onlyATalkThatIsOverAndBroughtNothingFoldsAway() throws {
    #expect(try link(#","state":"answered""#).foldsAway)
    #expect(try !link(#","state":"answered","brought":true"#).foldsAway)
    #expect(try !link(#","state":"waiting""#).foldsAway)
    #expect(try !link(#","state":"done","work":true"#).foldsAway)
}

@Test func workWithoutAPageKeepsWhatCameOfIt() throws {
    let work = try #require(try notice(#"{"conversation":{"id":null,"name":"Backups","state":"failed","work":true,"words":"It stopped."}}"#).conversationLink)
    #expect(work.id == nil && work.words == "It stopped.")
}

@Test func aSideOnAnotherComputerIsNamedApartFromIt() throws {
    let json = #"{"id":"c1","kind":"group","conversation":{"peer":{"id":"lead@laptop","name":"Lead on laptop","label":"Lead","place":"laptop"}}}"#
    let far = try ConversationCapsule(link(), page: JSONDecoder().decode(Bot.self, from: Data(json.utf8)))
    #expect([far.name, far.place] == ["Lead", "laptop"])
    #expect(try ConversationCapsule(link(), page: talk()).place == nil)
}

@Test func aPageSaysWhereARoundBeginsAndWhatASideHandedOn() throws {
    let round = try notice(#"""
        {"text":"","style":"round","round":{"n":3,"carries":[{"n":1,"topic":"Backups","state":"answered"},{"n":2,"topic":null,"state":null}],
        "topic":"Friday launch","state":"waiting","level":"auto","open":true,"work":false}}
        """#).data.round
    #expect(round?.topic == "Friday launch" && round?.carries.map(\.topic) == ["Backups", nil])
    #expect(try notice(#"{"style":"round","round":{"n":1,"carries":[]}}"#).data.round?.state == nil, "just begun")
    let card = try notice(#"{"conclusion":{"home":"a","to":"Ada","text":"Fine.","level":"ask","foldable":true}}"#).data.conclusion
    #expect(card?.to == "Ada" && card?.level == "ask" && card?.foldable == true)
}

@Test func aCapsuleThatMovedLeavesNothingToRead() throws {
    #expect(try !notice(#"{"text":"","removed":true}"#).isShown)
}

@Test func conversationIsAGroupWithItsOwnMarker() throws {
    let json = #"{"id":"c1","kind":"group","name":"Egan ⇄ Owen","members":["egan"],"conversation":{"peer":{"id":"owen@desk","name":"Owen"}}}"#
    let bot = try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    #expect(bot.isGroup && bot.isConversation)
    #expect(bot.conversation?.peer == Bot.Peer(id: "owen@desk", name: "Owen"))
    // Kept by the copy the widgets and the badge read.
    #expect(try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(bot)).isConversation)
    #expect(try !JSONDecoder().decode(Bot.self, from: Data(#"{"id":"g","kind":"group"}"#.utf8)).isConversation)
}

@Test func aNoticeAndWordsTheHostPutInAThreadAreCapsulesTheUsersOwnNever() throws {
    var row = try notice(#"{"conversation":{"id":"c1","name":"Owen"}}"#)
    #expect(row.conversationLink?.id == "c1")
    row.kind = "user"
    #expect(row.conversationLink == nil)
    row.data.from = "host"
    #expect(row.conversationLink?.id == "c1")
}

@Test func theOtherSideShowsItsBotsMarkAndAThreadOfTheReadersBotAThreads() throws {
    func mark(_ more: String) throws -> ConversationLink.Mark? {
        try link(more).mark(owner: "egan") { ["egan": "Egan", "owen": "Owen", "tess": "Tess"][$0] }
    }
    #expect(try mark(#","bot":"tess""#) == .bot("tess"))
    #expect(try mark(#","bot":"egan""#) == .thread, "its thread, by its title")
    #expect(try mark(#","bot":"owen","work":true"#) == .thread)
    #expect(try mark("") == nil && mark(#","bot":"gone""#) == nil, "not on this computer")
    let chat = ConversationLink(id: "c1", name: "Egan", bot: "egan")
    #expect(chat.mark(owner: "egan") { _ in "Egan" } == .bot("egan"), "in a thread: its bot")
}

@Test func aConversationIsNamedByItsSidesAsTheOthersMaySeeThem() throws {
    func talk(_ members: String, _ conversation: String) throws -> Bot {
        let json = #"{"id":"c","kind":"group","name":"An old name","members":\#(members),"conversation":\#(conversation)}"#
        return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    }
    let threads = #""threads":[{"id":"t1","taskId":"1","title":"Fix login","botId":"a"},{"id":"t2","taskId":"2","title":"Secret roadmap","botId":"a"}]"#
    let siblings = try talk(#"["t1","t2"]"#, #"{\#(threads),"sides":[{"id":"t1","name":"Fix login","bot":"a"},{"id":"t2","name":"Linear thread 2","bot":"a"}]}"#)
    #expect(siblings.talkName == "Fix login ⇄ Linear thread 2" && siblings.sides.map(\.bot) == ["a", "a"])
    #expect(!siblings.hasTwoBots)
    #expect(try !talk(#"["a","t1"]"#, "{\(threads)}").hasTwoBots)
    #expect(try talk(#"["a","b"]"#, "{}").hasTwoBots)
    let three = try talk(#"["a","b","c"]"#, #"{"sides":[{"id":"a","name":"Ada"},{"id":"b","name":"Bo"},{"id":"c","name":"Cy"}]}"#)
    #expect(three.talkName == "Ada, Bo, Cy")
    #expect(try talk(#"["a","b"]"#, "{}").talkName == "An old name", "an older host names only the pair")

    let asks = try notice(#"{"request":{"to":[{"id":"b","name":"Bo","state":"waiting"}]}}"#).data
    #expect(three.asked(by: asks).map(\.stands) == [.waiting])
    #expect(siblings.asked(by: asks).isEmpty, "the other one, plainly")
}

@Test func aCapsuleOfSeveralNamesThreeEachWithHowItStands() throws {
    func capsule(_ states: [String], _ state: String, waiting: Int = 0) throws -> ConversationCapsule {
        let with = states.enumerated().map { #"{"id":"\#($0)","name":"Bot \#($0)","state":"\#($1)"}"# }.joined(separator: ",")
        let page = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"c1","kind":"group","waiting":\#(waiting)}"#.utf8))
        return try ConversationCapsule(link(#","state":"\#(state)","with":[\#(with)]"#), page: page)
    }
    let two = try capsule(["answered", "waiting"], "waiting")
    #expect(two.several.map(\.stands) == [.answered, .waiting] && two.state == nil && !two.waiting && two.count == nil)
    #expect(try capsule(["waiting"], "waiting", waiting: 1).state == "Waiting for you")
    #expect(try capsule(["answered"], "stopped").state == "Stopped")
    let five = try capsule(["answered", "waiting", "failed", "passed", "waiting"], "waiting")
    #expect(five.several.count == 3 && five.more == 2 && five.count == "3/5")
}

@Test func aGroupSaysWhoIsAnsweringAndWhoSumsUp() throws {
    let json = #"""
    {"id":"g","kind":"group","answering":[
        {"id":"a","name":"Ada","bot":"a","working":true,"sumsUp":false,"activity":"Searching files…","startedAt":10,"needsYou":false},
        {"id":"b","name":"Bo","bot":"b","working":false,"sumsUp":true}]}
    """#
    let bot = try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    #expect(bot.answering.map(\.working) == [true, false] && bot.answering.map(\.sumsUp) == [false, true])
    func step(_ id: String, _ author: String, _ at: Int64) throws -> Entry {
        let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"author":"\#(author)","bookkeeping":false}"#.utf8))
        return Entry(id: id, seq: at, botId: "g", rev: at, kind: "tool", turn: 1, data: data, createdAt: at, updatedAt: at)
    }
    let entries = try [step("old", "a", 5), step("now", "a", 12), step("other", "b", 13)]
    #expect(Entry.steps(of: bot.answering[0], in: entries).map(\.id) == ["now"], "of the turn it is in")
}

@Test func whomAMessageAsksIsReadWhateverElseItsRequestSays() throws {
    func to(_ request: String) throws -> [Asked]? {
        try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"x","request":\#(request)}"#.utf8)).request?.to
    }
    // The key of an agent's own question.
    #expect(try to(#""q1""#) == nil)
    #expect(try to(#"{"to":[{"id":"b","name":"Bo","state":"answered"}]}"#) == [Asked(id: "b", name: "Bo", state: "answered")])
    // Its bot is gone.
    #expect(try to(#"{"to":[{"id":"b"}]}"#)?.map(\.name) == [L10n.tr("A deleted bot")])
}

/// Hosts before 2.66.0: goes when `VersionMismatch.minHost` reaches 2.66.0.
@Test func onAHostOf2_65_0ATalkThatStillWaitsStaysInTheChatAndOnlyThoseThatAreOverFold() throws {
    let talks = try ["queued", "sent", "completed", "failed", "cancelled"].map { try link(#","status":"\#($0)","incoming":false"#) }
    #expect(talks.map(\.foldsAway) == [false, false, true, true, true])
    #expect(talks.map(\.state) == ["waiting", "waiting", "answered", "failed", "stopped"])
    let work = try ["sent", "completed", "failed"].map { try link(#","status":"\#($0)","lead":"handedOut""#) }
    #expect(work.map(\.state) == ["waiting", "done", "failed"] && !work.contains(where: \.foldsAway))
    #expect(try link(#","state":"waiting""#).work == nil, "one of today stays as it is")
}

/// Hosts before 2.66.0: goes when `VersionMismatch.minHost` reaches 2.66.0.
@Test func whatAnExchangeCameToOnAHostOf2_65_0ShowsUnderTheMessageItEndedWithOnceAndToWhomItWent() throws {
    let data = try JSONDecoder().decode(EntryData.self, from: Data(#"""
    {"text":"Agreed.","reports":[
        {"home":"a","to":"Mira","delivery":"home","level":"ask","text":"Keep four weeks.","foldable":true,"through":4},
        {"home":"b","to":"Owen","delivery":"history","level":"allow","text":"Ask again in May.","through":4},
        {"home":"a","to":null,"level":null,"text":"Nobody pays.","through":4},
        {"home":"a","to":"Mira","text":" Agreed. ","through":4}]}
    """#.utf8))
    #expect(data.conclusionsOn.map(\.to) == ["Mira", nil, nil])
    #expect(data.conclusionsOn.map(\.text) == ["Keep four weeks.", "Ask again in May.", "Nobody pays."])
    #expect(data.conclusionsOn.map(\.level) == ["ask", "allow", "allow"] && data.conclusionsOn[0].foldable == true)
}

/// Hosts before 2.66.0: goes when `VersionMismatch.minHost` reaches 2.66.0.
@Test func whatAHostOf2_65_0ToldAThreadStaysOnItsPageAsWhatItWasTold() throws {
    func told(_ status: String, at anchor: String?) throws -> [ConversationLink] {
        var told = try notice(#"{"text":"Fix the login.","from":"host","conversationAnchor":\#(anchor.map { "\"\($0)\"" } ?? "null"),"conversation":{"id":"c","name":"Ada","status":"\#(status)","incoming":true}}"#)
        told.kind = "user"
        // The app's own copy, too.
        return try [told, JSONDecoder().decode(Entry.self, from: JSONEncoder().encode(told))].map { try #require($0.conversationLink) }
    }
    // They come with no anchor too.
    for link in try told("completed", at: nil) + told("completed", at: "exchange:c:followup:1") {
        #expect(link.name == "Ada" && link.state == nil && !link.foldsAway, "nobody answers it")
    }
    for (status, state) in [("completed", "answered"), ("failed", "failed"), ("cancelled", "stopped")] {
        for link in try told(status, at: "m1") {
            #expect(link.state == state && !link.foldsAway, "an answer says how it ended")
        }
    }
}

/// Hosts before 2.66.0: goes when `VersionMismatch.minHost` reaches 2.66.0.
@Test func whatCameHomeFromAHostOf2_65_0NamesWhoseItIsHowItEndedAndWhatItIsHeldTo() throws {
    func home(_ kind: String, _ more: String) throws -> ConversationLink {
        var entry = try notice(#"{"text":"Settled with Owen: Keep…","from":"host","conclusion":{"from":"Owen","topic":"Backups","text":"Keep four weeks.","level":"ask"\#(more)}}"#)
        entry.kind = kind
        return try #require(entry.conversationLink)
    }
    for kind in ["notice", "user"] {
        let link = try home(kind, #","conversation":"c","to":"Ada","failed":false"#)
        #expect(link.id == "c" && link.name == "Owen" && link.topic == "Backups" && link.level == "ask")
        #expect(link.state == "answered" && !link.foldsAway)
    }
    let alone = try home("notice", #","conversation":"","to":null,"failed":true"#)
    #expect(alone.id == nil && alone.state == "failed" && alone.words == "Keep four weeks.", "one with no page has its words")
    #expect(try notice(#"{"text":"","conclusion":{"home":"a","to":"Ada","text":"Fine.","level":"allow"}}"#).conversationLink == nil)
}

@Test func aConclusionThatNamesNobodyStillShows() throws {
    let data = try JSONDecoder().decode(EntryData.self, from: Data(
        #"{"text":"","conclusion":{"home":"a","to":null,"text":"Done.","level":"allow"}}"#.utf8))
    #expect(data.conclusion?.text == "Done." && data.conclusion?.to == nil)
}
