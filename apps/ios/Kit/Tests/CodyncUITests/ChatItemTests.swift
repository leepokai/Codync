import Foundation
import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// The chat shows user messages and the bot's messages (Grok Bot's `send_message`), each its
/// own bubble; what the bot writes along the way, and room passes, stay out of it.
@Test func chatShowsOnlyMessagesForTheUser() {
    func entry(_ seq: Int64, _ kind: String, _ text: String? = nil, final: Bool? = nil) -> Entry {
        var data = EntryData(text: text)
        data.final = final
        return Entry(id: "e\(seq)", seq: seq, botId: "b", rev: seq, kind: kind, turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }
    let ids = { (items: [ChatItem]) in items.compactMap { if case let .entry(e, _) = $0.kind { e.id } else { nil } } }

    let turn = [entry(1, "user", "Fix it"), entry(2, "agent", "I'll read it first.", final: false),
                entry(3, "agent", "Found it.", final: true), entry(4, "tool_call", "Edit"),
                entry(5, "agent", "Fixed.", final: true), entry(6, "agent", "(pass)", final: false)]
    #expect(ids(ChatItem.build(turn)) == ["e1", "e3", "e5"])
}

/// Tables, rules and nested lists, as agents write them.
@Test func markdownBlocksParseTablesRulesAndNesting() {
    let blocks = MarkdownBlocks.parse("""
    | Name | Size |
    |---|:-:|
    | a | 1 |
    ---
    - top
      - inner
    | not a table
    """)
    #expect(blocks == [
        .table(header: ["Name", "Size"], rows: [["a", "1"]]),
        .rule,
        .bullet("top", marker: "•", depth: 0),
        .bullet("inner", marker: "◦", depth: 1),
        .paragraph("| not a table"),
    ])
}

@Test func messagesWithoutClientNoncesHaveDistinctRowAndSeparatorIdentities() {
    let entries = ["", "", nil].enumerated().map { index, nonce in
        Entry(id: "incoming-\(index)", seq: Int64(index), botId: "b", rev: Int64(index), kind: "user", turn: 1,
              data: EntryData(text: "Incoming message \(index)", clientNonce: nonce),
              createdAt: Int64(index) * 7_200_000, updatedAt: 0)
    }
    let items = ChatItem.build(entries)
    let messageIDs = items.compactMap { item -> String? in
        if case .entry = item.kind { item.id } else { nil }
    }
    #expect(messageIDs == entries.map(\.id))
    #expect(Set(items.map(\.id)).count == items.count)
}

@Test func optimisticMessageKeepsItsRowIdentityAfterAcknowledgement() {
    let data = EntryData(text: "Sent message", clientNonce: "client-nonce")
    let optimistic = Entry(id: "local-client-nonce", seq: 0, botId: "b", rev: 0, kind: "user", turn: 1,
                           data: data, createdAt: 0, updatedAt: 0)
    var delivered = optimistic
    delivered.id = "server-entry"
    delivered.seq = 10
    delivered.rev = 11
    let pendingItems = ChatItem.build([optimistic])
    let deliveredItems = ChatItem.build([delivered])
    #expect(pendingItems.map(\.id) == deliveredItems.map(\.id))
}

/// The working indicator unfolds the running turn's work, without what the chat or memory already show.
@Test func workingStepsAreTheRunningTurnsWork() {
    func entry(_ id: String, _ kind: String, turn: Int64 = 2, text: String? = nil, status: String? = nil,
               final: Bool? = nil, bookkeeping: Bool? = nil) -> Entry {
        var data = EntryData(text: text ?? id, status: status)
        data.final = final
        data.bookkeeping = bookkeeping
        return Entry(id: id, seq: 0, botId: "b", rev: 0, kind: kind, turn: turn, data: data, createdAt: 0, updatedAt: 0)
    }
    let entries = [
        entry("old", "tool", turn: 1), entry("u2", "user"), entry("thinking", "thought"), entry("blank", "thought", text: "  "),
        entry("says", "agent"), entry("terminal", "tool", status: "in_progress", bookkeeping: false),
        entry("memory", "tool", bookkeeping: true), entry("unflagged", "tool"),
        entry("plan", "plan"), entry("reply", "agent", final: true), entry("card", "permission"),
        entry("pass", "agent", text: "(pass)"),
        entry("q", "user", turn: 3, status: "queued"),
    ]
    #expect(Entry.workingSteps(entries).map(\.id) == ["thinking", "says", "terminal", "plan"])
}

/// A subagent's steps sit under its launch in its turn, even when other work came between them; one whose launch isn't
/// there stays.
@Test func aSubagentsStepsSitUnderItsLaunch() {
    func tool(_ id: String, parent: String? = nil, turn: Int64 = 1) -> Entry {
        var data = EntryData(text: id, status: "completed")
        data.toolCallId = id
        data.parent = parent
        return Entry(id: id, seq: 0, botId: "b", rev: 0, kind: "tool", turn: turn, data: data, createdAt: 0, updatedAt: 0)
    }
    let steps = [tool("a"), tool("b"), tool("a1", parent: "a"), tool("b1", parent: "b"), tool("a2", parent: "a"),
                 tool("lost", parent: "gone"), tool("self", parent: "self"), tool("later", parent: "a", turn: 2)]
    #expect(Entry.nested(steps).map { "\($0.entry.id):\($0.depth)" } == ["a:0", "a1:1", "a2:1", "b:0", "b1:1", "lost:0", "self:0", "later:0"])
}

/// A subagent's launch reads its kind, tokens and time once finished, or that it runs in the background; a field of a
/// shape the app doesn't know leaves the rest.
@Test func aSubagentsLaunchReadsItsTotals() throws {
    #expect(Subagent(kind: "general-purpose", background: false).line == nil)
    #expect(Subagent(kind: "general-purpose", tokens: 42310, durationMs: 6287).line == "general-purpose · 42.3k tokens · 6 s")
    #expect(Subagent(kind: "Explore", tokens: 812, durationMs: 125_000).line == "Explore · 812 tokens · 2 min")
    #expect(Subagent(kind: "general-purpose", background: true).line == "general-purpose · in background")
    #expect([1150, 2000, 123_456, 1_200_000].map { Subagent(tokens: $0).line } == ["1.2k tokens", "2k tokens", "123k tokens", "1.2M tokens"])
    let odd = try JSONDecoder().decode(EntryData.self, from: Data(#"{"subagent": {"kind": "x", "tokens": "many"}}"#.utf8))
    #expect(odd.subagent?.kind == "x" && odd.subagent?.tokens == nil)
    let notAnObject = try JSONDecoder().decode(EntryData.self, from: Data(#"{"subagent": 3}"#.utf8))
    #expect(notAnObject.subagent?.kind == nil)
}

/// The unfolded steps are one scroll view that hugs them and scrolls past its cap.
@MainActor @Test func aCappedScrollViewHugsItsContentAndScrollsPastTheCap() {
    func height(_ content: CGFloat) -> CGFloat {
        UIHostingController(rootView: CappedHeight(max: 280) { ScrollView { Color.clear.frame(height: content) } })
            .sizeThatFits(in: CGSize(width: 390, height: 2000)).height
    }
    #expect(height(100) == 100)
    #expect(height(1000) == 280)
}

/// The queue's card hugs its rows, and past its cap they scroll instead of pushing the chat away.
@MainActor @Test func theQueueCardHugsItsRowsAndScrollsPastTheCap() {
    let suite = "ChatItemTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    let store = BotStore(computer: Computer(id: "queue", name: "Mac", signKey: ""), storage: storage) { _ in
        throw HostError.unreachable
    }
    defer { store.retire() }
    func height(_ rows: Int) -> CGFloat {
        let entries = (0..<rows).map {
            Entry(id: "e\($0)", seq: Int64($0), botId: "b", rev: 0, kind: "user", turn: 1,
                  data: EntryData(text: "Waiting \($0)", status: "queued"), createdAt: 0, updatedAt: 0)
        }
        return UIHostingController(rootView: QueuedMessages(entries: entries).environment(store))
            .sizeThatFits(in: CGSize(width: 390, height: 2000)).height
    }
    #expect(height(1) < 60)
    #expect(height(3) > height(1) && height(3) < 190)
    #expect(height(25) == 190)
}

/// Find searches what messages say: not time separators, notices or the bot's work along the way.
@MainActor @Test func findSearchesOnlyMessageText() {
    func entry(_ seq: Int64, _ kind: String, _ text: String, final: Bool? = nil) -> Entry {
        var data = EntryData(text: text)
        data.final = final
        return Entry(id: "e\(seq)", seq: seq, botId: "b", rev: seq, kind: kind, turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }
    let items = ChatItem.build([entry(1, "user", "find the plan"), entry(2, "agent", "planning", final: false),
                                entry(3, "agent", "The plan, and the Plan", final: true), entry(4, "notice", "plan saved")])
    let found = ChatView.findable(items)
    #expect(found.map(\.text) == ["find the plan", "The plan, and the Plan"])
    #expect(ConversationFind.matches(in: found, query: "plan").count == 3)
}

@Test func aRoutinesRunsInARowAreOneCountedLine() {
    var seq: Int64 = 0
    func notice(_ text: String, routine: String, runId: String? = nil, retry: Bool? = nil, after: Int64 = 1000) -> Entry {
        seq += 1
        var data = EntryData(text: text)
        data.routineId = routine
        data.runId = runId
        data.retry = retry
        return Entry(id: "e\(seq)", seq: seq, botId: "b", rev: seq, kind: "notice", turn: 1, data: data,
                     createdAt: seq * 1000 + after, updatedAt: 0)
    }
    func run(_ routine: String, _ name: String, after: Int64 = 1000) -> Entry {
        notice("Routine · \(name)", routine: routine, runId: "r", after: after)
    }
    let lines = { (entries: [Entry]) in
        ChatItem.build(entries).compactMap { item -> String? in
            switch item.kind {
            case .entry(let e, _): e.data.text
            case .routineRuns(let e, _, let count): "\(e.data.text ?? "") (\(count))"
            case .separator: "—"
            default: nil
            }
        }
    }
    let scouts = (0..<12).map { _ in run("a", "Scout") } + [run("a", "Scout triage")]
    #expect(lines(scouts) == ["—", "Routine · Scout triage (13)"])
    #expect(ChatItem.build(scouts).last?.id == scouts[0].id, "the line keeps its identity as runs join it")
    #expect(lines([run("a", "A"), run("a", "A"), run("b", "B"), run("a", "A"),
                   notice("Routine could not finish: no", routine: "a", runId: "r", retry: false), run("a", "A"),
                   notice("Updated routine: A", routine: "a"), run("a", "A"),
                   run("a", "A", after: 4_000_000)])
        == ["—", "Routine · A (2)", "Routine · B", "Routine · A", "Routine could not finish: no", "Routine · A",
            "Updated routine: A", "—", "Routine · A (2)"], "anything between runs starts a new line, a pause alone doesn't")
    // An older host's failure notice has no retry key.
    var failed = notice("Routine could not finish: old", routine: "a", runId: "r")
    failed.data.style = "error"
    #expect(lines([run("a", "A"), failed]) == ["—", "Routine · A", "Routine could not finish: old"])
}

@Test func aTwiceDailyRoutinesRunsAreOneLineUnderTheLatestRunsSeparator() {
    func checkIn(_ i: Int64, at ms: Int64) -> Entry {
        var data = EntryData(text: "Routine · Check in")
        data.routineId = "c"
        data.runId = "r\(i)"
        return Entry(id: "c\(i)", seq: i, botId: "b", rev: i, kind: "notice", turn: 1, data: data, createdAt: ms, updatedAt: 0)
    }
    func shape(_ items: [ChatItem]) -> [String] {
        items.compactMap { item -> String? in
            switch item.kind {
            case .separator(let date): "\(item.id) @\(Int64(date.timeIntervalSince1970 * 1000))"
            case .routineRuns(let e, _, let count): "\(item.id) \(e.id) (\(count))"
            case .entry(let e, _): e.id
            default: nil
            }
        }
    }
    let hour: Int64 = 3_600_000
    // 5 PM and 2 AM, from Dec 10 5 PM to Dec 16 5 PM.
    let start: Int64 = 1_796_922_000_000
    let runs = (Int64(0)..<13).map { i in checkIn(i, at: start + (i + 1) / 2 * 9 * hour + i / 2 * 15 * hour) }
    let latest = runs[12].createdAt
    #expect(shape(ChatItem.build(runs)) == ["sep-c0 @\(latest)", "c0 c12 (13)"])
    // A line that starts within the hour of a message gets its own separator once a later run joins it.
    var said = checkIn(99, at: 0)
    said.kind = "user"
    #expect(shape(ChatItem.build([said, checkIn(0, at: 60_000), checkIn(1, at: 9 * hour)]))
        == ["sep-c99 @0", "c99", "sep-c0 @\(9 * hour)", "c0 c1 (2)"])
}

/// Show routine runs off hides a run's line and its automatic retry; a failure that waits on the user, "Created
/// routine" and a workflow's lines (a `runId`, no routine) stay.
@Test func hidingRoutineRunsKeepsWhatTheUserNeeds() {
    func notice(_ seq: Int64, _ text: String, routine: String? = "a", runId: String? = nil, retry: Bool? = nil,
                style: String? = nil) -> Entry {
        var data = EntryData(text: text)
        data.routineId = routine
        data.runId = runId
        data.retry = retry
        data.style = style
        return Entry(id: "e\(seq)", seq: seq, botId: "b", rev: seq, kind: "notice", turn: 1, data: data,
                     createdAt: seq * 1000, updatedAt: 0)
    }
    let entries = [
        notice(1, "Created routine: A"),
        notice(2, "Routine · A", runId: "r", style: "info"),
        notice(3, "Routine could not finish: limit. Trying again in 5 minutes.", runId: "r", retry: false, style: "info"),
        notice(4, "Routine could not finish: timed out", runId: "r", retry: true, style: "error"),
        notice(5, "Workflow · Release", routine: nil, runId: "wr"),
    ]
    #expect(entries.showingRoutineRuns(false).map(\.data.text)
        == ["Created routine: A", "Routine could not finish: timed out", "Workflow · Release"])
    #expect(entries.showingRoutineRuns(true) == entries)
}

@Test func everyRoundHasItsCapsuleAndTalksInARowThatBroughtNothingAreOneLineWhateverTimeIsBetween() {
    func row(_ seq: Int64, _ link: ConversationLink?, hours: Int64 = 0) -> Entry {
        var data = EntryData(text: "Shipped")
        data.conversation = link
        return Entry(id: "e\(seq)", seq: seq, botId: "b", rev: seq, kind: "notice", turn: 1, data: data, createdAt: hours * 3_600_000 + seq, updatedAt: 0)
    }
    func talk(_ state: String, work: Bool? = nil, brought: Bool? = nil) -> ConversationLink {
        ConversationLink(id: "dex", name: "Dex", state: state, work: work, brought: brought)
    }
    func shape(_ entries: [Entry]) -> [String] {
        ChatItem.build(entries).compactMap { item in
            switch item.kind {
            case .conversation(let entry, _): entry.id
            case .talks(let run): "\(run.count) talks"
            case .entry: "row"
            default: nil
            }
        }
    }
    #expect(shape([row(1, talk("answered", brought: true)), row(2, talk("answered", brought: true))]) == ["e1", "e2"])
    #expect(shape([row(1, talk("answered")), row(2, talk("failed")), row(3, talk("passed"), hours: 5), row(4, nil, hours: 5),
                   row(5, talk("answered"), hours: 5)]) == ["3 talks", "row", "1 talks"])
    #expect(shape([row(1, talk("answered")), row(2, talk("waiting")), row(3, talk("done", work: true)), row(4, talk("answered"))])
        == ["1 talks", "e2", "e3", "1 talks"])
}

/// In a conversation between bots, one bot's chat and each thread of its ask under their own name.
@Test func aChatAndAThreadAskingInARowAreNamedApart() {
    let asked: [(author: String, thread: String?)] = [("a", nil), ("a", nil), ("a", "t1"), ("a", "t1"), ("a", "t2"), ("b", nil)]
    let entries = asked.enumerated().map { index, from in
        var data = EntryData(text: "Is it safe?")
        data.final = true
        data.author = from.author
        data.fromThread = from.thread.map { ThreadSender(taskId: $0, title: "Fix login", botId: from.author) }
        return Entry(id: "e\(index)", seq: Int64(index), botId: "c", rev: Int64(index), kind: "agent", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }
    let named = ChatItem.build(entries).compactMap { if case .entry(_, let groupStart) = $0.kind { groupStart } else { nil } }
    #expect(named == [true, false, true, false, true, true])
}

@Test func whatLedToEachOfTwoAnswersAtOnceIsOneLineUnderItsOwn() throws {
    func entry(_ id: String, _ turn: Int64, _ author: String, _ kind: String, _ more: String) throws -> Entry {
        let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"author":"\#(author)",\#(more)}"#.utf8))
        return Entry(id: id, seq: turn, botId: "g", rev: turn, kind: kind, turn: turn, data: data, createdAt: 0, updatedAt: 0)
    }
    func tool(_ id: String, _ turn: Int64, _ author: String) throws -> Entry { try entry(id, turn, author, "tool", #""bookkeeping":false"#) }
    func says(_ id: String, _ turn: Int64, _ author: String) throws -> Entry { try entry(id, turn, author, "agent", #""text":"x","final":true"#) }
    let entries = try [tool("passed", 1, "b"), tool("a1", 2, "a"), tool("b1", 3, "b"), tool("a2", 2, "a"),
                       says("b says", 3, "b"), says("a says", 2, "a"), says("b again", 4, "b")]
    func rows(_ steps: Bool) -> [String] {
        ChatItem.build(entries, steps: steps).compactMap { item in
            switch item.kind {
            case .entry(let e, _): e.id
            case .steps(let steps): steps.map(\.id).joined(separator: " ")
            default: nil
            }
        }
    }
    #expect(rows(true) == ["b says", "b1", "a says", "a1 a2", "b again"])
    #expect(rows(false) == ["b says", "a says", "b again"])
}

@Test func theStepsBeforeAQuestionOnTheWayAreWithThoseOfTheAnswer() throws {
    func entry(_ id: String, _ turn: Int64, _ kind: String, _ more: String) throws -> Entry {
        let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"author":"a",\#(more)}"#.utf8))
        return Entry(id: id, seq: 1, botId: "g", rev: 1, kind: kind, turn: turn, data: data, createdAt: 0, updatedAt: 0)
    }
    let entries = try [entry("before", 2, "tool", #""bookkeeping":false"#),
                       entry("asks", 0, "agent", #""text":"x","final":true,"request":{"to":[{"id":"b","name":"Bo"}]}"#),
                       entry("after", 2, "tool", #""bookkeeping":false"#), entry("answers", 2, "agent", #""text":"x","final":true"#)]
    let rows = ChatItem.build(entries, steps: true).compactMap { item in
        switch item.kind {
        case .entry(let e, _): e.id
        case .steps(let steps): steps.map(\.id).joined(separator: " ")
        default: nil
        }
    }
    #expect(rows == ["asks", "answers", "before after"])
}

@Test func aMessageThatAsksOthersOrWasWrittenElsewhereSaysSoOverIt() throws {
    let more = ["", #","request":{"to":[{"id":"b","name":"Bo"}]}"#, #","request":{"to":[{"id":"b","name":"Bo"}]}"#, #","fromChat":true"#]
    let entries = try more.enumerated().map { at, more in
        let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"author":"a","text":"x","final":true\#(more)}"#.utf8))
        return Entry(id: "\(at)", seq: Int64(at), botId: "g", rev: 1, kind: "agent", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }
    let heads = ChatItem.build(entries).compactMap { if case let .entry(_, groupStart) = $0.kind { groupStart } else { nil } }
    #expect(heads == [true, true, false, true])
}
