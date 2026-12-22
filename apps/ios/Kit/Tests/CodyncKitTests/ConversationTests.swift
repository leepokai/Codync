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
    #expect(try ConversationCapsule([link("cancelled")], conversation: nil).state == "Failed")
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
    #expect(done.state == "Settled" && done.level == .ask && done.conclusion?.text == "Fine.")
    #expect(ConversationCapsule.joins([handed], settled))
    #expect(!ConversationCapsule.joins([handed, settled], handed))
    let alone = try notice(#"{"conclusion":{"conversation":"","from":"Owen","text":"Fine.","level":"allow"}}"#)
    #expect(alone.conversationId != nil && !ConversationCapsule.joins([alone], alone))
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
