import Foundation
import Testing
@testable import CodyncKit

private func notice(_ data: String) throws -> Entry {
    let json = #"{"id":"e1","botId":"egan","seq":1,"rev":1,"createdAt":1,"updatedAt":1,"turn":0,"kind":"notice","data":\#(data)}"#
    return try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
}

private func link(_ status: String, _ more: String = "") throws -> Entry {
    try notice(#"{"conversation":{"id":"c1","name":"Owen","status":"\#(status)"\#(more)}}"#)
}

private func talk(waiting: Int = 0) throws -> Bot {
    let json = #"{"id":"c1","kind":"group","members":["egan"],"waiting":\#(waiting),"conversation":{"level":"auto","threads":[]}}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

@Test func capsuleSaysWhichWayItWentAndWhatIsStillOpen() throws {
    let asked = try link("sent", #","incoming":true"#)
    let answered = try link("completed")
    #expect(ConversationCapsule([asked], conversation: nil).lead == "From")
    #expect(ConversationCapsule([asked], conversation: nil).state == "Working")
    #expect(try ConversationCapsule([asked], conversation: talk(waiting: 1)).state == "Waiting for you")
    #expect(ConversationCapsule([answered], conversation: nil).lead == "Messaged")
    #expect(try ConversationCapsule([answered], conversation: talk(waiting: 1)).state == nil)
    #expect(ConversationCapsule([answered, asked], conversation: nil).lead == "{count} messages with")
    #expect(try ConversationCapsule([answered, link("failed")], conversation: nil).failed)
    let stopped = try ConversationCapsule([link("cancelled")], conversation: nil)
    #expect(stopped.state == "Stopped" && !stopped.failed)
    let stoppedWork = try ConversationCapsule([link("cancelled", #","lead":"handedOut""#)], conversation: nil)
    #expect(stoppedWork.state == "Stopped" && !stoppedWork.failed)
    #expect(try ConversationCapsule([answered], conversation: talk()).level == .auto)
    let mine = try ConversationCapsule([link("completed", #","lead":"asked","incoming":false"#)], conversation: nil)
    #expect([mine.lead, mine.state] == ["Asked", "Answered"])
}

@Test func handedOutWorkStandsAsItsTaskAndWhatItSettledOnClosesTheCapsule() throws {
    let handed = try link("completed", #","lead":"handedOut""#)
    let lost = try link("failed", #","lead":"asked","incoming":true"#)
    let capsule = ConversationCapsule([handed, lost], conversation: nil)
    #expect(capsule.lead == "Handed out" && !capsule.failed && capsule.state == nil)
    let settled = try notice(#"{"conclusion":{"conversation":"c1","from":"Owen","text":"Fine.","level":"ask"}}"#)
    let done = try ConversationCapsule([handed, settled], conversation: talk())
    #expect(done.state == "Done" && done.level == .ask && done.conclusion?.text == "Fine.")
    #expect(ConversationCapsule.joins([handed], settled))
    #expect(!ConversationCapsule.joins([handed, settled], handed))
    let alone = try notice(#"{"conclusion":{"conversation":"","from":"Owen","text":"Fine.","level":"allow"}}"#)
    #expect(alone.conversationId != nil && !ConversationCapsule.joins([alone], alone))
}

@Test func settledItSaysWhatItWasAboutInPlaceOfItsLeadingWords() throws {
    let settled = try notice(#"{"conclusion":{"conversation":"c1","from":"Owen","topic":"Friday launch","text":"Fine.","level":"ask"}}"#)
    let done = try ConversationCapsule([link("completed"), settled], conversation: talk())
    #expect(done.lead == nil && done.topic == "Friday launch" && done.state == "Settled")
    #expect(try ConversationCapsule([link("sent"), settled], conversation: talk()).lead == "Messaged", "still going on, as before")
    // Handed out work is named by its task, and says how that ended.
    let handed = try link("completed", #","lead":"handedOut""#)
    let work = ConversationCapsule([handed, settled], conversation: nil)
    #expect(work.lead == nil && work.topic == nil && work.state == "Done")
    let alone = try notice(#"{"conclusion":{"conversation":"","from":"Backups","text":"It stopped.","level":"allow","failed":true}}"#)
    #expect(ConversationCapsule([alone], conversation: nil).state == "Failed")
}

@Test func aCapsuleOpensItsPageAtWhatItSettledOn() throws {
    var assigned = try link("completed")
    assigned.data.conversationAnchor = "assignment"
    #expect(ConversationCapsule([assigned], conversation: nil).anchor == "assignment")
    var settled = try notice(#"{"conclusion":{"conversation":"c1","from":"Owen","text":"Fine.","level":"allow"}}"#)
    #expect(ConversationCapsule([assigned, settled], conversation: nil).anchor == "assignment", "no card there")
    settled.data.conversationAnchor = "answer"
    #expect(ConversationCapsule([assigned, settled], conversation: nil).anchor == "answer")
}

@Test func bothSidesOfOneExchangeShareACardWhichSaysAgainOnlyWhatDiffers() throws {
    let reports = try notice(#"""
        {"reports":[{"home":"a","to":"Ada","from":"Bo","topic":"Backups","level":"allow","text":" Fine. ","through":4,"foldable":false},
        {"home":"b","to":"Bo","delivery":"history","topic":"Backups","level":"allow","text":"Mine.","through":4},
        {"home":"a","to":"Ada","from":"Bo","topic":null,"level":"ask","text":"Later.","through":9,"failed":true},
        {"home":"b","to":"Bo","topic":"Schedule","level":"ask","text":"Mine.","through":9}]}
        """#).data.reports ?? []
    let cards = ConclusionCard.cards(reports, above: "Fine.")
    #expect(cards.map(\.id) == [4, 9] && cards.map(\.topic) == ["Backups", "Schedule"] && cards.map(\.failed) == [false, true])
    #expect(cards[0].parts.map(\.same) == [true, false])
    #expect(cards[0].parts.map(\.level) == [nil, nil] && cards[0].parts.map(\.topic) == [nil, nil], "Allow is never written out")
    #expect(cards[1].parts.map(\.level) == [.ask, .ask], "held on both sides, each says so")
    let alone = Conclusion(conversation: "", from: "Bo", to: "Ada", topic: "Schedule", text: "Fine.", level: "ask")
    let inPlace = ConclusionCard(alone, failed: true)
    #expect(inPlace.topic == "Schedule" && inPlace.failed && inPlace.parts.map(\.report.to) == ["Ada"] && inPlace.parts.map(\.level) == [.ask])
}

@Test func aSideOnAnotherComputerIsNamedApartFromIt() throws {
    let json = #"{"id":"c1","kind":"group","conversation":{"peer":{"id":"lead@laptop","name":"Lead on laptop","label":"Lead","place":"laptop"}}}"#
    let far = try ConversationCapsule([link("completed")], conversation: JSONDecoder().decode(Bot.self, from: Data(json.utf8)))
    #expect([far.name, far.place] == ["Lead", "laptop"])
    let near = try ConversationCapsule([link("completed")], conversation: talk())
    #expect(near.place == nil)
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

@Test func capsuleUsesTheOtherThreadAndPreservesItsLink() throws {
    var conversation = try talk()
    conversation.conversation?.counterparts = ["egan": "#1425 docs", "t": "Tests"]
    var relay = try link("completed")
    relay.kind = "user"
    #expect(relay.conversationId == nil)
    relay.data.from = "host"
    #expect(relay.conversationId == "c1")
    #expect(ConversationCapsule([relay], conversation: conversation).name == "#1425 docs")
    relay.botId = "t"
    #expect(ConversationCapsule([relay], conversation: conversation).name == "Tests")
}

@Test func capsuleShowsTheMarkOfTheSideItNames() throws {
    // In thread `t` of Egan, unless `lane` says otherwise.
    func side(_ members: String, _ more: String, lane: String = "t", peer: String = "null") throws -> String? {
        var row = try link("completed", more)
        row.botId = lane
        let json = #"{"id":"c1","kind":"group","members":\#(members),"conversation":{"threads":[],"peer":\#(peer)}}"#
        return try ConversationCapsule.otherSide([row], in: JSONDecoder().decode(Bot.self, from: Data(json.utf8)), owner: "egan")
    }
    let asked = #","lead":"asked""#
    let answer = #","incoming":true"#
    #expect(try side(#"["egan","owen"]"#, "", lane: "egan") == "owen", "the bot's own chat")
    #expect(try side(#"["egan","t"]"#, asked) == "egan", "its own bot's chat")
    #expect(try side(#"["t","u"]"#, answer) == "u", "another thread")
    #expect(try side(#"["owen","t"]"#, "") == "owen", "another bot")
    // Not a side itself: the conversation its task came from, where its own bot answers.
    #expect(try side(#"["owen","egan"]"#, asked) == "egan")
    #expect(try side(#"["owen","egan"]"#, answer) == "egan")
    #expect(try side(#"["egan","owen"]"#, "") == "owen", "what its bot wrote for it")
    #expect(try side(#"["owen"]"#, answer, peer: #"{"id":"app:cursor","name":"Cursor"}"#) == "owen", "an outside app's thread")
    #expect(try side(#"["egan"]"#, answer, peer: #"{"id":"owen@desk","name":"Owen"}"#) == nil, "a bot on another computer")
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
