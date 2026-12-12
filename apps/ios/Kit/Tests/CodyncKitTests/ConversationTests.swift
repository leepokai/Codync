import Foundation
import Testing
@testable import CodyncKit

@Test func conversationLineSaysWhichWayItWentAndWhatIsStillOpen() throws {
    let json = """
    {"id":"e1","botId":"egan","seq":1,"rev":1,"createdAt":1,"updatedAt":1,"turn":0,"kind":"notice",
     "data":{"text":"Review feat/login","style":"info",
             "conversation":{"id":"c1","name":"Owen","status":"sent","incoming":true}}}
    """
    let asked = try #require(try JSONDecoder().decode(Entry.self, from: Data(json.utf8)).data.conversation)
    #expect([asked].lead == "Message from")
    #expect([asked].state(waiting: false) == "Working")
    #expect([asked].state(waiting: true) == "Waiting for you")
    let answered = ConversationLink(id: "c1", name: "Owen", status: "completed")
    #expect([answered].lead == "Messaged")
    #expect([answered].state(waiting: true) == nil)
    #expect(![answered].failed)
    #expect([answered, asked].lead == "{count} messages with")
    #expect([answered, asked].state(waiting: false) == "Working")
    #expect([answered, ConversationLink(id: "c1", name: "Owen", status: "failed")].failed)
    #expect([ConversationLink(id: "c1", name: "Owen", status: "cancelled")].failed)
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
