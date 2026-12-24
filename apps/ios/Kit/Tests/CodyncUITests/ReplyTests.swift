import Foundation
import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

private func message(_ id: String, kind: String, final: Bool? = nil, text: String = "Hello") -> Entry {
    var data = EntryData(text: text)
    data.final = final
    data.author = kind == "agent" ? "b1" : nil
    return Entry(id: id, seq: 1, botId: "b1", rev: 1, kind: kind, turn: 1, data: data, createdAt: 1, updatedAt: 1)
}

@Test func onlyMessagesTheComputerHasCanBeQuoted() {
    #expect(message("u", kind: "user").isReplyable)
    #expect(message("a", kind: "agent", final: true).isReplyable)
    #expect(!message("a", kind: "agent", final: false).isReplyable, "narration is a step, not a message")
    #expect(!message("n", kind: "notice").isReplyable)
    #expect(!message("local-x", kind: "user").isReplyable, "not on the computer yet")
    #expect(message("a", kind: "agent", final: true).replyQuote == ReplyQuote(id: "a", author: "b1", text: "Hello"))
    #expect(message("u", kind: "user").replyQuote.author == "user")
}

@Test func aPartialQuoteStillDecodes() throws {
    let json = #"{"id":"e","botId":"b","seq":1,"rev":1,"kind":"user","turn":1,"data":{"text":"Why?","replyTo":{"id":"a"}},"createdAt":1,"updatedAt":1}"#
    let e = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    #expect(e.data.replyTo?.id == "a")
    #expect(e.data.replyTo?.text == "")
}

@MainActor @Test func aReplySendsItsTargetAndShowsTheQuoteAtOnce() async throws {
    let suite = "ReplyTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: Computer(id: "reply", name: "Mac", signKey: ""), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"lastAt":1}}"#)
    #expect(await until { store.connection == .online })

    store.setComposerDraft("Why?", for: "b1")
    #expect(store.sendComposerDraft(to: "b1", replyTo: message("a", kind: "agent", final: true).replyQuote))
    #expect(store.chat("b1").last?.data.replyTo?.id == "a")
    #expect(store.composerDraft(for: "b1").isEmpty)
    #expect(await until { await fake.replyTos == ["a"] })
}

@Test func aSelectedPartStandsForTheMessageInItsQuote() throws {
    let answer = message("a", kind: "agent", final: true)
    let quote = answer.replyQuote(part: "  the risky step \n")
    #expect(quote.id == "a")
    #expect(quote.text == "the risky step")
    #expect(quote.selectedPart == "the risky step")
    #expect(answer.replyQuote(part: " \n").part == nil, "nothing selected quotes the whole message")
    #expect(answer.replyQuote.selectedPart == nil)
    #expect(answer.replyQuote(part: String(repeating: "x", count: 5000)).text.count == 4000)
    let stored = #"{"id":"a","author":"b","text":"the risky step","part":true}"#
    #expect(try JSONDecoder().decode(ReplyQuote.self, from: Data(stored.utf8)).selectedPart == "the risky step")
}

@MainActor @Test func aReplyToASelectedPartSendsThatPart() async throws {
    let suite = "ReplyTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: Computer(id: "reply-part", name: "Mac", signKey: ""), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"lastAt":1}}"#)
    #expect(await until { store.connection == .online })

    store.setComposerDraft("Why?", for: "b1")
    #expect(store.sendComposerDraft(to: "b1", replyTo: message("a", kind: "agent", final: true).replyQuote(part: "the risky step")))
    #expect(store.chat("b1").last?.data.replyTo?.text == "the risky step")
    #expect(await until { await fake.replyParts == ["the risky step"] })
    #expect(await fake.replyTos == ["a"])
}

@MainActor @Test func aMessagesTextOffersSelectTextRightAfterCopy() {
    let answer = message("a", kind: "agent", final: true)
    let reactions = ReactionPick(emoji: [], chosen: []) { _ in }
    let menu = MessageMenu.of(answer, reactions: reactions, reply: {}, selectText: {})
    // A voice note's Download follows Select Text, as on Android.
    #expect(menu.textItems(more: [MenuItem("Download") {}]).map(\.title) == ["Copy", "Select Text", "Download", "Reply"])
    // A picture's or a file's menu has none, nor the viewer's.
    #expect(menu.items(copy: [MenuItem("Copy image") {}]).map(\.title) == ["Copy image", "Reply"])
    #expect(menu.inViewer(reactions: reactions) {}.textItems().map(\.title) == ["Copy", "Reply"])
}

/// A chat's rows can't be selected in place, so the menu is the one way to a part of a message: also of one that takes no
/// reply (a thread's, one that didn't go, any while the app or the computer needs an update).
@MainActor @Test func everyMessageWithTextOffersSelectTextAlsoWhereItTakesNoReply() {
    let answer = message("a", kind: "agent", final: true)
    let reactions = ReactionPick(emoji: [], chosen: []) { _ in }
    let menu = MessageMenu.of(answer, reactions: reactions, reply: nil, selectText: {})
    #expect(menu.textItems().map(\.title) == ["Copy", "Select Text"])
    #expect(!MessageMenu.offersSelectText(message("f", kind: "user", text: " \n")), "files only")
}

@MainActor private func textView(in view: UIView) -> UITextView? {
    view as? UITextView ?? view.subviews.lazy.compactMap { textView(in: $0) }.first
}

/// Select Text holds the whole message as written: code and tables, which the row shows in boxes of their own, too.
@MainActor @Test func selectTextReachesCodeAndTables() {
    let text = "Run it:\n\n```sh\nmake all\n```\n\n| Step | Time |\n| --- | --- |\n| Build | 2 min |"
    let host = UIHostingController(rootView: SelectTextSheet(text: text, reply: nil))
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 700))
    window.rootViewController = host
    window.isHidden = false
    host.view.layoutIfNeeded()
    let shown = textView(in: host.view)
    #expect(shown?.text == text)
    #expect(shown?.isSelectable == true)
}
