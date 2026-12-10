import Foundation
import Testing
@testable import CodyncKit

@Test func conversationRowSaysHowItsRequestStands() throws {
    let json = """
    {"id":"e1","botId":"egan","seq":1,"rev":1,"createdAt":1,"updatedAt":1,"turn":0,"kind":"notice",
     "data":{"text":"Review feat/login","style":"info","conversation":{"id":"c1","name":"Owen","status":"sent"}}}
    """
    let link = try #require(try JSONDecoder().decode(Entry.self, from: Data(json.utf8)).data.conversation)
    #expect(link.title == "Talking with {name}")
    #expect(link.state(waiting: false) == "Working")
    #expect(link.state(waiting: true) == "Waiting for you")
    let ended = ConversationLink(id: "c1", name: "Owen", status: "completed")
    #expect(ended.title == "Conversation with {name}")
    #expect(ended.state(waiting: true) == "Replied")
    #expect(ConversationLink(id: "c1", name: "Owen", status: "failed").state(waiting: false) == "Didn't complete")
    #expect(ConversationLink(id: "c1", name: "Owen", status: "cancelled").state(waiting: false) == "Cancelled")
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
