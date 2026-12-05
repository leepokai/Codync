import SwiftUI
import Testing
@testable import CodyncUI

private func row(_ id: String, user: Bool = false, status: Bool = false) -> ConversationRow {
    ConversationRow(id, isUserMessage: user, isStatus: status) { EmptyView() }
}

private let atEnd = ConversationUpdate.List(ids: ["a", "b"], following: true, atEnd: true, scrollingToEnd: false)

/// A send at the end used to go in without the pop and only look animated when the list had a long way to move.
@Test func aMessageSentAtTheEndPopsInWithTheListMovingUpToIt() {
    let change = ConversationUpdate(from: atEnd, to: [row("a"), row("b"), row("user-1", user: true)], jump: false, reduceMotion: false)
    #expect(change.sent == true && change.scrolls == false && change.apply == .pop)
}

@Test func aMessageSentWhileScrolledAwayPopsInAndGlidesDown() {
    var list = atEnd
    list.following = false
    list.atEnd = false
    let change = ConversationUpdate(from: list, to: [row("a"), row("b"), row("user-1", user: true)], jump: false, reduceMotion: false)
    #expect(change.sent == true && change.scrolls == true && change.apply == .pop)
}

/// Fast sends: the next one goes in while the glide to the previous one is still on its way.
@Test func aMessageSentDuringAGlidePopsInToo() {
    var list = atEnd
    list.atEnd = false
    list.scrollingToEnd = true
    let change = ConversationUpdate(from: list, to: [row("a"), row("b"), row("user-1", user: true)], jump: false, reduceMotion: false)
    #expect(change.sent == true && change.scrolls == true && change.apply == .pop)
}

/// While a reply runs the working line stays last: the sent message goes in above it and still counts as sent.
@Test func aMessageSentAboveTheWorkingLineCountsAsSent() {
    let list = ConversationUpdate.List(ids: ["a", "working"], following: false, atEnd: false, scrollingToEnd: false)
    let change = ConversationUpdate(from: list, to: [row("a"), row("user-1", user: true), row("working", status: true)],
                                    jump: false, reduceMotion: false)
    #expect(change.sent == true && change.scrolls == true && change.apply == .pop)
}

/// The host's copy of a sent message keeps the optimistic row's id: nothing goes in again.
@Test func theHostsCopyOfASentMessageIsNotANewSend() {
    let list = ConversationUpdate.List(ids: ["a", "user-1"], following: true, atEnd: true, scrollingToEnd: false)
    let change = ConversationUpdate(from: list, to: [row("a"), row("user-1", user: true)], jump: false, reduceMotion: false)
    #expect(change.sent == false && change.scrolls == false && change.apply == .instant)
}

@Test func earlierMessagesLoadingAboveAreNotASend() {
    let list = ConversationUpdate.List(ids: ["a", "b"], following: false, atEnd: false, scrollingToEnd: false)
    let change = ConversationUpdate(from: list, to: [row("u0", user: true), row("a"), row("b")], jump: false, reduceMotion: false)
    #expect(change.sent == false && change.scrolls == false && change.apply == .keepingPlace)
}

@Test func aReplyArrivingAtTheEndPopsIn() {
    let change = ConversationUpdate(from: atEnd, to: [row("a"), row("b"), row("c")], jump: false, reduceMotion: false)
    #expect(change.sent == false && change.scrolls == false && change.apply == .pop)
}

@Test func reducedMotionSendsWithoutThePop() {
    let change = ConversationUpdate(from: atEnd, to: [row("a"), row("b"), row("user-1", user: true)], jump: false, reduceMotion: true)
    #expect(change.sent)
    #expect(change.apply != .pop)
}

@Test func theFirstRowsGoInWithoutAPop() {
    let list = ConversationUpdate.List(ids: [], following: true, atEnd: true, scrollingToEnd: false)
    let change = ConversationUpdate(from: list, to: [row("a"), row("user-1", user: true)], jump: false, reduceMotion: false)
    #expect(change.sent == false && change.scrolls == false && change.apply == .instant)
}
