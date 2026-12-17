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

    #expect(ids(ChatItem.thread(transcript, chat: [card, chatOnly], threadId: "thread-1", working: true)) == ["told", "card", "reply"])
    #expect(ids(ChatItem.thread(transcript, chat: [card, chatOnly], threadId: "thread-1", working: false)) == ["told", "card", "reply", "mine"])
    // The card pinned over the composer is outside the scrolling rows.
    #expect(ids(ChatItem.thread(transcript, chat: [card, chatOnly], threadId: "thread-1", working: false, pinned: "card")) == ["told", "reply", "mine"])
    // A task no thread has taken has nothing of the chat's.
    #expect(ids(ChatItem.thread(transcript, chat: [card], threadId: nil, working: false)) == ["told", "reply", "mine"])
}

/// A plan thread's own choice card goes after the other entries of its turn, as the desktop's `cardsLast` does.
@Test func aPlanThreadsChoiceCardIsLastInItsTurn() throws {
    let card = #"{"decision":true,"status":"pending","question":"Which?","choices":["A","B"]}"#
    let transcript = [
        try entry("u1", kind: "user", data: #"{"text":"Plan it"}"#, at: 10),
        try entry("c1", kind: "notice", data: card, at: 20),
        try entry("a1", kind: "agent", data: #"{"text":"Asked","final":true}"#, at: 30),
        try entry("u2", kind: "user", data: #"{"text":"A"}"#, at: 40, turn: 2),
        try entry("c2", kind: "notice", data: card, at: 50, turn: 2),
    ].threadTranscript
    #expect(transcript.rest.map(\.id) == ["u1", "a1", "c1", "u2", "c2"])
    // An answered card stays before what its answer made (the started notice).
    let answered = [
        try entry("c3", kind: "notice", data: #"{"decision":true,"status":"answered"}"#, at: 60, turn: 3),
        try entry("n3", kind: "notice", data: #"{"text":"Working · Plan started"}"#, at: 70, turn: 3),
    ].threadTranscript
    #expect(answered.rest.map(\.id) == ["c3", "n3"])
}
