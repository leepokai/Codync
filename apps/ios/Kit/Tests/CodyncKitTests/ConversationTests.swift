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

@Test func bothSidesAreNamedAsTheOtherMaySeeThemUnderTheirBots() throws {
    func talk(_ members: String, _ conversation: String) throws -> Bot {
        let json = #"{"id":"c","kind":"group","name":"An old name","members":\#(members),"conversation":\#(conversation)}"#
        return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    }
    func sides(_ bot: Bot) -> [String]? { bot.sides { ["a": "Ada", "b": "Bo"][$0] }?.map { "\($0.name)/\($0.bot ?? "-")" } }
    let threads = #""threads":[{"id":"t1","taskId":"1","title":"Fix login","botId":"a"},{"id":"t2","taskId":"2","title":"Secret roadmap","botId":"a"}]"#
    let siblings = try talk(#"["t1","t2"]"#, #"{\#(threads),"counterparts":{"t1":"Linear thread 2","t2":"Fix login"}}"#)
    #expect(sides(siblings) == ["Fix login/a", "Linear thread 2/a"])
    #expect(!siblings.hasTwoBots)
    #expect(try !talk(#"["a","t1"]"#, "{\(threads)}").hasTwoBots)
    #expect(try talk(#"["a","b"]"#, "{}").hasTwoBots)
    #expect(try sides(talk(#"["a"]"#, #"{"peer":{"id":"x@laptop","name":"X on laptop"}}"#)) == ["Ada/a", "X on laptop/-"])
    #expect(try sides(talk(#"["a","b"]"#, "{}")) == nil, "an older host names only the pair")
}
