import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func entry(_ id: String, kind: String, data: String, at: Int64, botId: String = "thread-1", turn: Int = 1) throws -> Entry {
    let json = #"{"id":"\#(id)","seq":\#(at),"botId":"\#(botId)","rev":1,"kind":"\#(kind)","turn":\#(turn),"data":\#(data),"createdAt":\#(at),"updatedAt":1}"#
    return try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
}

/// A thread's chat (Android's `ThreadChatItemsTest`): what it was told on top, its messages and what it put in the
/// bot's chat, without its steps or, while it works, the user's waiting messages.
@Test func aThreadsChatIsWhatItWasToldItsMessagesAndWhatItPutInTheChat() throws {
    let ids = { (items: [ChatItem]) in items.compactMap { if case let .entry(e, _) = $0.kind { e.id } else { nil } } }
    let transcript = [
        try entry("told", kind: "user", data: #"{"text":"Fix login","from":"host"}"#, at: 10),
        try entry("tool", kind: "tool", data: "{}", at: 20),
        try entry("thought", kind: "thought", data: #"{"text":"Hmm"}"#, at: 21),
        try entry("reply", kind: "agent", data: #"{"text":"Done","final":true}"#, at: 30),
        try entry("mine", kind: "user", data: #"{"text":"Also the tests","status":"queued"}"#, at: 40),
    ].threadTranscript
    let card = try entry("card", kind: "permission", data: #"{"status":"pending","thread":{"id":"thread-1","title":"Fix login"}}"#, at: 25, botId: "b")
    let chatOnly = try entry("chat", kind: "agent", data: #"{"text":"Hi","final":true}"#, at: 26, botId: "b")

    #expect(ids(ChatItem.thread(transcript, chat: [card, chatOnly], threadId: "thread-1", cardId: nil, working: true)) == ["told", "card", "reply"])
    #expect(ids(ChatItem.thread(transcript, chat: [card, chatOnly], threadId: "thread-1", cardId: nil, working: false)) == ["told", "card", "reply", "mine"])
    // A task no thread has taken has nothing of the chat's.
    #expect(ids(ChatItem.thread(transcript, chat: [card], threadId: nil, cardId: nil, working: false)) == ["told", "reply", "mine"])
}

/// The card a thread waits on is its last row, however much the agent wrote after asking (the desktop's `waitingCard`):
/// its task's card from the bot's chat, else a plan thread's own latest pending one; an answered card stays where it came.
@Test func theCardAThreadWaitsOnIsItsLastRow() throws {
    let ids = { (items: [ChatItem]) in items.compactMap { if case let .entry(e, _) = $0.kind { e.id } else { nil } } }
    let transcript = [
        try entry("tool", kind: "tool", data: "{}", at: 10),
        try entry("reply", kind: "agent", data: #"{"text":"Asked; going on","final":true}"#, at: 30),
    ].threadTranscript
    let card = { (status: String) in
        try entry("card", kind: "notice", data: #"{"decision":true,"status":"\#(status)","question":"Which?","choices":["A","B"],"thread":{"id":"thread-1","title":"Fix login"}}"#, at: 20, botId: "b")
    }
    #expect(ids(ChatItem.thread(transcript, chat: [try card("pending")], threadId: "thread-1", cardId: "card", working: false)) == ["reply", "card"])
    #expect(ids(ChatItem.thread(transcript, chat: [try card("answered")], threadId: "thread-1", cardId: "card", working: false)) == ["card", "reply"])

    let plan = [
        try entry("u1", kind: "user", data: #"{"text":"Plan it"}"#, at: 10),
        try entry("c1", kind: "notice", data: #"{"decision":true,"status":"pending","question":"Which?","choices":["A","B"]}"#, at: 20),
        try entry("a1", kind: "agent", data: #"{"text":"Asked","final":true}"#, at: 30),
    ].threadTranscript
    #expect(ids(ChatItem.thread(plan, chat: [], threadId: "thread-1", cardId: nil, working: false)) == ["u1", "a1", "c1"])
}

/// A removed card, or one answered, is no card the thread waits on.
@Test func aRemovedOrAnsweredCardIsNoneTheThreadWaitsOn() throws {
    let own = try entry("own", kind: "notice", data: #"{"decision":true,"status":"pending"}"#, at: 10)
    let removed = try entry("removed", kind: "notice", data: #"{"decision":true,"status":"pending","removed":true}"#, at: 20)
    let answered = try entry("answered", kind: "notice", data: #"{"decision":true,"status":"answered"}"#, at: 30)
    #expect([own, removed, answered].waitingCard(chat: [], cardId: nil)?.id == "own")
    #expect([answered].waitingCard(chat: [], cardId: nil) == nil)
    #expect([Entry]().waitingCard(chat: [removed], cardId: "removed") == nil)
    #expect([own].waitingCard(chat: [], cardId: "gone")?.id == "own")
}
