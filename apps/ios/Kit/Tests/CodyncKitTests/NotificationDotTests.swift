import Foundation
import Testing
@testable import CodyncKit

private func bot(_ json: String) throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

private func task(_ status: WorkTask.Status, origin: WorkTask.ThreadOrigin? = .user, dot: NotificationDot? = nil) -> WorkTask {
    WorkTask(id: "t", title: "Ship", status: status, thread: "thread-1", origin: origin, dot: dot)
}

@Test func amberWinsOverRedWhichWinsOverWhite() {
    #expect([NotificationDot.unread, .needsYou, .failed].max() == .needsYou)
    #expect([NotificationDot.unread, .failed].max() == .failed)
    #expect([NotificationDot?.none, .unread, nil].highestDot { $0 } == .unread)
    #expect([NotificationDot?]().highestDot { $0 } == nil)
    #expect(NotificationDot.failed.accessibilityID == "dot-failed")
    #expect(NotificationDot.allCases.filter(\.clearsOnOpen) == [.failed, .unread], "amber waits for an answer")
}

@Test func aBotsDotIsTheHostsAndAnOlderHostsIsWorkedOutTheSameWay() throws {
    #expect(try bot(#"{"id":"b","unread":3,"waiting":0,"dot":"unread"}"#).dot == .unread)
    #expect(try bot(#"{"id":"b","unread":3,"waiting":1,"dot":"needsYou"}"#).dot == .needsYou)
    // The host says none: none, whatever the counts.
    #expect(try bot(#"{"id":"b","unread":2,"waiting":0,"dot":null}"#).dot == nil)
    // A newer host's dot this app doesn't know shows none.
    #expect(try bot(#"{"id":"b","unread":2,"dot":"sparkles"}"#).dot == nil)
    // A host before dots: amber while a card waits, else white while something is unread.
    #expect(try bot(#"{"id":"b","unread":3,"waiting":1}"#).dot == .needsYou)
    #expect(try bot(#"{"id":"b","unread":2}"#).dot == .unread)
    #expect(try bot(#"{"id":"b"}"#).dot == nil)
}

@Test func aBotsDotSurvivesTheWidgetsSnapshot() throws {
    // None is left out of the snapshot, which then works it out from the counts: the host's own rule, so the same.
    let read = try bot(#"{"id":"b","unread":0,"dot":null}"#)
    #expect(try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(read)).dot == nil)
    let amber = try bot(#"{"id":"b","unread":1,"waiting":1,"dot":"needsYou"}"#)
    #expect(try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(amber)).dot == .needsYou)
}

@Test func aTaskSaysWhoStartedItAndItsDot() throws {
    let wire = #"{"id":"b","work":[{"id":"t1","status":"done","thread":"thread-1","origin":"user","dot":"unread"},"#
        + #"{"id":"t2","status":"failed","thread":"thread-2","origin":"bot","dot":"failed"},"#
        + #"{"id":"t3","status":"done","origin":"someone","dot":"sparkles"}]}"#
    let work = try bot(wire).work
    #expect(work.map(\.origin) == [.user, .bot, nil])
    #expect(work.map(\.dot) == [.unread, nil, nil])
}

@Test func aThreadABotStartedNeverCountsInTheThreadsTab() throws {
    // Even if a host sent it a dot, a bot's thread shows and counts none.
    let mine = task(.done, dot: .unread)
    let theBots = task(.needsYou, origin: .bot, dot: .needsYou)
    var b = try bot(#"{"id":"b"}"#)
    b.work = [mine, theBots]
    #expect(theBots.dot == nil)
    #expect(ThreadSections.dot(in: [b]) { $0 } == .unread)
    b.work = [theBots]
    #expect(ThreadSections.dot(in: [b]) { $0 } == nil)
    b.work = [mine, task(.failed, dot: .failed)]
    #expect(ThreadSections.dot(in: [b]) { $0 } == .failed, "red over white")
}

@Test func anOlderHostsThreadsHaveNoDots() throws {
    let older = try bot(#"{"id":"b","unread":1,"work":[{"id":"t","status":"failed","thread":"thread-1"}]}"#)
    #expect(older.work[0].dot == nil)
    #expect(ThreadSections.dot(in: [older]) { $0 } == nil)
    // A host before dots says nothing about who started it: its row shows the plain mark, the switch or not.
    #expect(older.work[0].threadMark(botStatus: false) == .status(.failed))
}

@Test func aFoldedGroupShowsTheHighestDotOfItsThreads() throws {
    var b = try bot(#"{"id":"b","name":"Builder"}"#)
    b.work = [task(.done, dot: .unread), task(.waiting, origin: .bot, dot: .needsYou)]
    let sections = ThreadSections([b], grouping: .bot, key: \.id, computer: { _ in "Mac" }, bot: { $0 })
    #expect(sections.groups.map(\.dot) == [.unread])
}

private func heading(_ work: [WorkTask], botStatus: Bool = false) throws -> ThreadMark? {
    var b = try bot(#"{"id":"b","name":"Builder"}"#)
    b.work = work
    return ThreadSections([b], grouping: .bot, key: \.id, computer: { _ in "Mac" }, bot: { $0 }, botStatus: { _ in botStatus })
        .groups.first?.folded?.mark
}

@Test func aFoldedHeadingTakesNothingFromABotsThreadsByDefault() throws {
    #expect(try heading([task(.done, dot: .unread), task(.failed, origin: .bot)]) == .dot(.unread))
    // The bug: a group with only a bot's failed run kept a coral dot nobody could clear.
    #expect(try heading([task(.done), task(.failed, origin: .bot), task(.working, origin: .bot)]) == nil)
    #expect(try heading([task(.failed), task(.working, origin: .bot)]) == nil, "a failure already seen isn't news")
    #expect(try heading([task(.needsYou, origin: .bot), task(.working)]) == .status(.working))
    #expect(try heading([task(.done, origin: .bot)]) == nil)
}

@Test func withTheSwitchOnAFoldedHeadingTakesTheHighestStatusOfABotsThreads() throws {
    #expect(try heading([task(.done), task(.working, origin: .bot)], botStatus: true) == .status(.working))
    #expect(try heading([task(.working, origin: .bot), task(.stopped, origin: .bot)], botStatus: true) == .status(.failed))
    #expect(try heading([task(.failed, origin: .bot), task(.done, dot: .unread)], botStatus: true) == .dot(.unread))
}

@Test func aBotStartedThreadWaitingOnTheUserIsUnderNeedsYouOnlyWithTheSwitchOn() throws {
    var b = try bot(#"{"id":"b","name":"Builder"}"#)
    b.work = [task(.needsYou, origin: .bot)]
    let off = ThreadSections([b], grouping: .none, key: \.id, computer: { _ in "Mac" }, bot: { $0 })
    #expect(off.needsYou.isEmpty && off.recent.map(\.mark) == [nil], "its bot's chat carries its card")
    let on = ThreadSections([b], grouping: .none, key: \.id, computer: { _ in "Mac" }, bot: { $0 }, botStatus: { _ in true })
    #expect(on.needsYou.map(\.mark) == [.status(.needsYou)])
}

@Test func aThreadRowHasOneMarkThatIsItsDotWhileUnseen() {
    // The user's thread: the dot while unseen, the spinner while working, a dimmed coral mark once a failure is seen.
    #expect(task(.needsYou, dot: .needsYou).threadMark(botStatus: false) == .dot(.needsYou))
    #expect(task(.working, dot: .unread).threadMark(botStatus: false) == .status(.working))
    #expect(task(.done, dot: .unread).threadMark(botStatus: false) == .dot(.unread))
    #expect(task(.done).threadMark(botStatus: false) == nil)
    #expect(task(.failed, dot: .failed).threadMark(botStatus: false) == .dot(.failed))
    #expect(task(.stopped).threadMark(botStatus: false) == .seenFailure(.stopped))
    #expect(task(.waiting).threadMark(botStatus: false) == .status(.waiting))
    // A bot's thread, by default: no mark at all.
    for status in [WorkTask.Status.failed, .stopped, .done, .needsYou, .working, .waiting] {
        #expect(task(status, origin: .bot).threadMark(botStatus: false) == nil)
    }
    // With the switch on: its plain mark, never dimmed, nothing once done, and still never a dot.
    #expect(task(.failed, origin: .bot).threadMark(botStatus: true) == .status(.failed))
    #expect(task(.done, origin: .bot).threadMark(botStatus: true) == nil)
    #expect(task(.needsYou, origin: .bot).threadMark(botStatus: true) == .status(.needsYou))
    #expect(task(.working, origin: .bot).threadMark(botStatus: true) == .status(.working))
    #expect(ThreadMark.seenFailure(.failed).accessibilityID == "mark-failed-seen")
    #expect(ThreadMark.status(.stopped).accessibilityID == "mark-failed")
    #expect(ThreadMark.dot(.unread).accessibilityID == "dot-unread")
}

@Test func theIconCountsOnlyWhatWaitsNeverAnOlderHostsUnread() throws {
    let current = try JSONDecoder().decode(PushAlert.self, from: Data(#"{"title":"T","body":"B","unread":4,"waiting":1}"#.utf8))
    #expect(current.waiting == 1)
    let older = try JSONDecoder().decode(PushAlert.self, from: Data(#"{"title":"T","body":"B","unread":4}"#.utf8))
    #expect(older.waiting == nil)
}
