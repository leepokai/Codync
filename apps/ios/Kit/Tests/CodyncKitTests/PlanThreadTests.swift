import Foundation
import Testing
@testable import CodyncKit

private func row(_ json: String) throws -> WorkTask { try JSONDecoder().decode(WorkTask.self, from: Data(json.utf8)) }

private func bot(_ work: [WorkTask]) throws -> Bot {
    var b = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Builder"}"#.utf8))
    b.work = work
    return b
}

@Test func aPlansRowReadsItsKindAndPlanLinks() throws {
    let plan = try row("""
    {"id":"p","title":"Auth","status":"needsYou","kind":"plan","origin":"user","seat":false,"hold":"gate","startCard":true,
     "planDoc":{"version":3,"title":"Auth plan","savedAt":1700},"started":["w1","w2"]}
    """)
    #expect(plan.isPlan)
    #expect(plan.planDoc == PlanVersion(version: 3, title: "Auth plan", savedAt: 1700))
    #expect(plan.planDoc?.label == "v3")
    #expect(plan.started == ["w1", "w2"])
    #expect(plan.startCard)
    #expect(plan.fromPlan == nil)
}

@Test func aWorkingRowNamesThePlanItStartedFrom() throws {
    let work = try row(#"{"id":"w1","title":"Build it","status":"working","fromPlan":{"task":"p","version":2}}"#)
    #expect(!work.isPlan && work.kind == .work)
    #expect(work.fromPlan == WorkTask.FromPlan(task: "p", version: 2))
    #expect(work.planDoc == nil && work.started.isEmpty && !work.startCard)
}

@Test func anOlderHostsRowAndUnknownPlanFieldsReadAsOrdinaryWork() throws {
    let old = try row(#"{"id":"t","title":"Old","status":"done"}"#)
    #expect(old.kind == .work && old.planDoc == nil && old.started.isEmpty)
    // A newer host's kind, or a plan field this app can't read, never fails the row.
    let newer = try row(#"{"id":"t","title":"New","status":"done","kind":"review","planDoc":{"title":"x"},"fromPlan":7}"#)
    #expect(newer.kind == .work && newer.planDoc == nil && newer.fromPlan == nil)
}

@Test(arguments: [#""mode""#, #""gate""#, #""copy""#, #""vault""#, #""""#, "7", "null", nil])
func aPlanItsHostDoesntSayTheSandboxHoldsNeverClaimsIt(hold: String?) throws {
    // Hosts before 2.64.0 also held plans by the agent's mode, Codync's checks or a copy, or named no hold.
    let field = hold.map { #","hold":\#($0),"sandboxReason":"bubblewrap isn't installed""# } ?? ""
    let old = try row(#"{"id":"p","title":"Auth","status":"working","kind":"plan"\#(field)}"#)
    #expect(old.isPlan && old.title == "Auth")
    #expect(old.planHoldExplanation == nil)
}

@Test func aPlanTheSandboxHoldsSaysSoAlsoFromTheAppsOwnCopy() throws {
    let held = try row(#"{"id":"p","title":"Auth","status":"working","kind":"plan","hold":"sandbox"}"#)
    #expect(held.planHoldExplanation?.hasPrefix("The OS sandbox keeps it from changing your files") == true)
    let kept = try JSONDecoder().decode(WorkTask.self, from: JSONEncoder().encode(held))
    #expect(kept.planHoldExplanation == held.planHoldExplanation)
}

@Test func aBotSaysWhyItsChatOpensNoPlanThread() throws {
    let held = try JSONDecoder().decode(Bot.self, from: Data(#"""
    {"id":"b","name":"Builder","planUnavailable":{"reason":"agent","text":"Plan mode isn't available here: Hermes runs its tools in its gateway."}}
    """#.utf8))
    #expect(held.planUnavailable == PlanUnavailable(reason: "agent", text: "Plan mode isn't available here: Hermes runs its tools in its gateway."))
    let open = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Builder","planUnavailable":null}"#.utf8))
    #expect(open.planUnavailable == nil)
    #expect(try bot([]).planUnavailable == nil, "an older host says nothing: plans open")
    // A reason a newer host adds still holds the plan back; one with no text to show reads as none, never a lost bot.
    let newer = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"B","planUnavailable":{"reason":"moon","text":"No."}}"#.utf8))
    #expect(newer.planUnavailable?.reason == "moon")
    let odd = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"B","planUnavailable":{"reason":"agent"}}"#.utf8))
    #expect(odd.planUnavailable == nil && odd.name == "B")
    let back = try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(held))
    #expect(back.planUnavailable == held.planUnavailable)
}

@Test func aPlansFieldsSurviveTheAppsOwnCopy() throws {
    let plan = try row(#"{"id":"p","title":"Auth","status":"done","kind":"plan","planDoc":{"version":1,"title":"A","savedAt":5},"started":["w"]}"#)
    let back = try JSONDecoder().decode(WorkTask.self, from: JSONEncoder().encode(plan))
    #expect(back == plan)
}

@Test func readPlanListsEveryVersionNewestFirst() throws {
    let json = ##"{"version":2,"title":"Auth","text":"# Auth\n- one","savedAt":9,"versions":[{"version":2,"title":"Auth","savedAt":9},{"version":1,"title":"First","savedAt":3,"text":""}]}"##
    let plan = try JSONDecoder().decode(PlanText.self, from: Data(json.utf8))
    #expect(plan.doc == PlanVersion(version: 2, title: "Auth", savedAt: 9))
    #expect(plan.text == "# Auth\n- one")
    #expect(plan.versions.map(\.version) == [2, 1])
    let lone = try JSONDecoder().decode(PlanText.self, from: Data(#"{"version":1,"title":"A","text":"x"}"#.utf8))
    #expect(lone.versions == [lone.doc], "the one shown is listed when the host lists none")
}

@Test func readPlansRefusalBeforeTheFirstSaveIsNoPlanYet() {
    #expect(PlanText.isNoPlanYet(HostError.http(400, "no plan saved yet")))
    #expect(!PlanText.isNoPlanYet(HostError.http(400, "no such plan")))
}

@Test func planEntriesCarryTheirLinks() throws {
    let decode = { (json: String) in try JSONDecoder().decode(EntryData.self, from: Data(json.utf8)) }
    let notice = try decode(#"{"text":"Planning · Auth","style":"info","planThread":{"id":"p","title":"Auth"}}"#)
    #expect(notice.planThread?.id == "p")
    let saved = try decode(#"{"text":"Plan saved · v3 · Auth","planDoc":{"version":3,"title":"Auth"}}"#)
    #expect(saved.planDoc?.version == 3)
    let first = try decode(#"{"text":"Add auth","status":"sent","planContext":"User: hi\nBot: hello"}"#)
    #expect(first.planContext == "User: hi\nBot: hello")
    let started = try decode(#"{"text":"Working · Auth started","planWork":["w1"]}"#)
    #expect(started.planWork == ["w1"])
}

@Test func aCreatedBotsLineNamesTheBotAndAnOlderComputersNamesNone() throws {
    let decode = { (json: String) in try JSONDecoder().decode(EntryData.self, from: Data(json.utf8)) }
    #expect(try decode(#"{"text":"Created bot Scout","createdBotId":"b1"}"#).createdBotId == "b1")
    #expect(try decode(#"{"text":"Created bot Scout"}"#).createdBotId == nil)
}

@Test func aPlanLinksToItsWorkAndWorkToItsPlan() {
    let plan = WorkTask(id: "p", title: "Auth", status: .done, kind: .plan, started: ["w1", "gone", "w2"])
    let one = WorkTask(id: "w1", title: "Server", status: .working, fromPlan: .init(task: "p", version: 3))
    let two = WorkTask(id: "w2", title: "Client", status: .waiting, fromPlan: .init(task: "p", version: 3))
    let work = [one, plan, two]
    let links = PlanLinks(plan, work: work)
    #expect(links.working.map(\.id) == ["w1", "w2"], "a thread no longer kept is left out")
    #expect(links.from == nil)
    let back = PlanLinks(one, work: work)
    #expect(back.working.isEmpty && back.from?.plan.id == "p" && back.from?.version == 3)
    #expect(PlanLinks(one, work: [one]).isEmpty, "a plan no longer kept: no line")
    #expect(PlanLinks.fromLine(plan, version: 3) == "From plan · Auth · v3")
    #expect(PlanLinks.workingLine(one) == "Working · Server")
}

@Test func aPlanListsWhereItsGroupPutsItBeforeTheGroupsOtherThreads() throws {
    let b = try bot([
        WorkTask(id: "w", title: "Work", status: .done, createdAt: 1, origin: .user),
        WorkTask(id: "p1", title: "Old plan", status: .done, createdAt: 2, origin: .user, kind: .plan),
        WorkTask(id: "p2", title: "Plan", status: .working, createdAt: 3, origin: .user, kind: .plan),
        WorkTask(id: "p3", title: "Asks", status: .needsYou, createdAt: 4, origin: .user, kind: .plan, startCard: true),
    ])
    for grouping in ThreadGrouping.allCases {
        let sections = ThreadSections([b], grouping: grouping, key: \.id, computer: { _ in "Mac" }, bot: { $0 })
        #expect(sections.needsYou.map(\.task.id) == ["p3"], "a plan whose start card waits needs the user")
        let listed = sections.groups.flatMap(\.rows) + sections.byStatus.flatMap(\.rows) + sections.recent
        #expect(Set(listed.map(\.task.id)) == ["w", "p1", "p2"], "no part of its own (\(grouping))")
    }
    for grouping in [ThreadGrouping.bot, .computer] {
        let group = try #require(ThreadSections([b], grouping: grouping, key: \.id, computer: { _ in "Mac" }, bot: { $0 }).groups.first)
        #expect(group.threads.map(\.task.id) == ["w"])
        #expect(group.plans.map(\.task.id) == ["p2", "p1"], "apart, newest first")
        #expect(group.rows.map(\.task.id) == ["p2", "p1", "w"], "plans, then threads (\(grouping))")
    }
    let flat = ThreadSections([b], grouping: .none, key: \.id, computer: { _ in "Mac" }, bot: { $0 })
    #expect(flat.recent.map(\.task.id) == ["p2", "p1", "w"], "ungrouped: in their normal place")
}

@Test func aPlanNotStartedYetStaysOpenInThreadsNeverInRecentOrDone() throws {
    let open = try row(#"{"id":"o","title":"Open","status":"done","kind":"plan","origin":"user","seat":false,"planOpen":true}"#)
    let record = try row(#"{"id":"r","title":"Record","status":"done","kind":"plan","origin":"user","seat":false,"started":["w"]}"#)
    #expect(open.planOpen && !record.planOpen)
    let sections = WorkSections([open, record])
    #expect(sections.outside.map(\.id) == ["o"], "in Threads, after the live ones")
    #expect(sections.recent.map(\.id) == ["r"], "a plan work started from is a record")
    #expect(sections.inUse == 0, "it takes no seat")
    #expect(open.line { $0 } == "Planning")
    #expect(record.line { $0 } == "Done")
    let byStatus = ThreadSections([try bot([open, record])], grouping: .status, key: \.id, computer: { _ in "Mac" }, bot: { $0 }).byStatus
    #expect(byStatus.map(\.group) == [.waiting, .rest], "by status: an open plan is never done")
}
