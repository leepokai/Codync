import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A phone with one computer, and what it keeps from launch to launch.
@MainActor private final class Phone {
    let storage: SharedStore.Context
    let computer: Computer
    private let suite: String
    private(set) var remote = FakeRemote(.ready(.direct))
    private(set) var accounts: AccountStore

    init(last: ThreadReference.Name? = nil) {
        (storage, suite) = context()
        computer = randomComputer("Mac")
        storage.computers = [computer]
        storage.lastThread = last.map { [computer] in ThreadReference(computerId: computer.id, botId: "b1", name: $0) }
        accounts = Self.launch(storage, remote)
    }

    private static func launch(_ storage: SharedStore.Context, _ remote: FakeRemote) -> AccountStore {
        AccountStore(storage: storage, cloud: nil) { BotStore(computer: $0, storage: storage) { _ in remote } }
    }

    func relaunch() {
        accounts.retire()
        remote = FakeRemote(.ready(.direct))
        accounts = Self.launch(storage, remote)
    }

    func close() {
        accounts.retire()
        storage.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }

    var store: BotStore { accounts.stores[computer.id]! }

    /// What the Threads tab shows.
    var page: String {
        switch accounts.threadsPage {
        case .new: "new"
        case .awaited: "awaited"
        case let .thread(target): target.task.id
        }
    }

    /// The computer is reached and says what Ada works on.
    func connect(_ work: String...) async {
        await remote.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0,"startThread":true,"threadKeepDays":30}"#)
        #expect(await until { await self.remote.subscribed })
        await remote.emit(#"{"type":"hello","hostId":"h1","rev":1,"catchUp":1}"#)
        await say(1, work)
        #expect(await until { self.store.rosterIsCurrent && self.store.hello?.threadKeepDays != nil })
    }

    func say(_ rev: Int, _ work: [String], name: String = "Ada") async {
        await remote.emit(#"{"type":"bot","rev":\#(rev),"bot":{"id":"b1","name":"\#(name)","rev":\#(rev),"work":[\#(work.joined(separator: ","))]}}"#)
        #expect(await until { self.store.bots["b1"]?.rev == Int64(rev) })
    }

    func show(_ task: String) throws {
        let item = try #require(accounts.item(computer.id, botId: "b1"))
        accounts.show(ThreadTarget(of: item, task: try #require(store.task(task, of: "b1"))))
    }

    /// Sends a new thread, which the computer takes as `t9`.
    func send(wait: Duration = .seconds(10)) async -> Task<Void, any Error> {
        await remote.setAnswer("startThread", #"{"botId":"b1","taskId":"t9"}"#)
        accounts.startThread()
        store.setComposerDraft("Fix the login", for: BotStore.newThreadDraft)
        let sent = Task { try await self.accounts.begin("Fix the login", as: NewThreadChoice(computerId: self.computer.id, botId: "b1"), on: self.store, setup: nil, wait: wait) }
        #expect(await until { self.store.composerDraft(for: BotStore.newThreadDraft).isEmpty })
        return sent
    }
}

/// The tab's page for a new thread with the phone's bot.
private struct NewThread: View {
    let computer: ComputerID
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        NavigationStack {
            NewThreadView(bots: accounts.item(computer, botId: "b1").map { [$0] } ?? [], plains: [], typing: .constant(false))
        }
    }
}

private func task(_ id: String, _ status: String = "done", thread: Bool = true, dot: String? = nil) -> String {
    let more = (thread ? #","thread":"th-\#(id)""# : "") + (dot.map { #","origin":"user","dot":"\#($0)""# } ?? "")
    return #"{"id":"\#(id)","title":"\#(id)","status":"\#(status)","createdAt":1\#(more)}"#
}

@MainActor struct ThreadsTabTests {
    @Test func theNextLaunchOpensTheThreadShownLast() async throws {
        let phone = Phone()
        defer { phone.close() }
        #expect(phone.page == "new", "there was none yet")
        await phone.connect(task("t1"), task("t2"))
        try phone.show("t1")
        phone.relaunch()
        #expect(phone.page == "t1")
    }

    @Test func aNewThreadHasItsPageBeforeTheComputerAnswers() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        phone.relaunch()
        let roster = [try #require(phone.accounts.item(phone.computer.id, botId: "b1"))]
        #expect(phone.store.hello == nil)
        #expect(phone.accounts.threadBots(in: roster).map(\.ref.botId) == ["b1"])
        #expect(phone.accounts.canStartThread(in: roster, hidden: ""))
        // One that can't start threads says so.
        await phone.remote.setHello(#"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0}"#)
        #expect(await until { phone.store.hello != nil })
        #expect(phone.accounts.threadBots(in: roster).isEmpty)
        #expect(!phone.accounts.canStartThread(in: roster, hidden: ""))
    }

    /// It stays as it was last seen while it shows, and the launch after that knows.
    @Test func aThreadDroppedWhileThePhoneWasAwayMakesWayAtTheNextLaunch() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"), task("t2"))
        try phone.show("t1")
        phone.relaunch()
        await phone.connect(task("t2"))
        #expect(phone.page == "t1")
        phone.relaunch()
        #expect(phone.page == "awaited")
    }

    @Test func aThreadThatIsGoneMakesWayForANewOne() async throws {
        let phone = Phone(last: .task("gone"))
        defer { phone.close() }
        await phone.accounts.findThread()
        #expect(phone.page == "awaited", "its computer hasn't said what it has")
        await phone.connect(task("t2"))
        await phone.accounts.findThread()
        #expect(phone.page == "new" && phone.storage.lastThread == nil)
    }

    @Test func aNotificationsThreadIsFoundAmongTheOlderOnesToo() async throws {
        let phone = Phone()
        defer { phone.close() }
        phone.accounts.show(ThreadReference(computerId: phone.computer.id, botId: "b1", name: .thread("th-1")))
        #expect(phone.page == "awaited")
        await phone.connect()
        await phone.accounts.findThread()
        #expect(phone.page == "t1" && phone.storage.lastThread?.name == .task("t1"))
    }

    @Test func aNewThreadKeepsItsPlaceOnlyWithWordsInIt() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        try phone.show("t1")
        phone.accounts.startThread()
        #expect(phone.page == "new")
        phone.accounts.leaveThreads()
        #expect(phone.page == "t1")

        phone.accounts.startThread()
        phone.store.setComposerDraft("Fix the login", for: BotStore.newThreadDraft)
        phone.accounts.leaveThreads()
        #expect(phone.page == "new")
        phone.relaunch()
        #expect(phone.page == "new")
        phone.store.setComposerDraft("", for: BotStore.newThreadDraft)
        phone.relaunch()
        #expect(phone.page == "t1")
    }

    @Test func whatIsPickedForANewThreadStaysWithItsWords() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        try phone.show("t1")
        let picked = NewThreadChoice(computerId: phone.computer.id, botId: "b1", cwd: "/work/site")
        phone.accounts.startThread()
        phone.accounts.newThread = picked
        phone.store.setComposerDraft("Fix the login", for: BotStore.newThreadDraft)
        try phone.show("t1")
        phone.accounts.startThread()
        #expect(phone.accounts.newThread == picked)
        phone.relaunch()
        #expect(phone.page == "new" && phone.accounts.newThread == picked)

        phone.store.setComposerDraft("", for: BotStore.newThreadDraft)
        phone.accounts.leaveThreads()
        phone.accounts.startThread()
        #expect(phone.accounts.newThread == nil, "without a word it starts over")
    }

    @Test func theAgentModelAndModePickedWithoutABotStayWithTheWordsToo() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        let gpt = ThreadPick(login: AgentLogin(backend: "codex", loginProfile: "work"), model: ThreadSetup.Model(id: "gpt-5", options: ["effort": "high"]))
        let plan = ThreadSetup.Approval(mode: "plan")
        phone.accounts.startThread()
        phone.accounts.newThread = NewThreadChoice(computerId: phone.computer.id).choosing(gpt, approval: plan)
        phone.store.setComposerDraft("Fix the login", for: BotStore.newThreadDraft)
        phone.relaunch()
        #expect(phone.accounts.newThread?.model == gpt && phone.accounts.newThread?.approval == plan)
    }

    @Test func aThreadDroppedOrItsBotOrComputerRemovedLeavesTheTab() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"), task("t2"), task("t3"))
        try phone.show("t1")
        phone.store.dropWork("b1", task: "t2")
        #expect(phone.page == "t1", "another thread was dropped")
        phone.store.dropWork("b1", task: "t1")
        #expect(phone.page == "new")
        try phone.show("t3")
        await phone.remote.emit(#"{"type":"bot","rev":2,"bot":{"id":"b1","deleted":true,"rev":2}}"#)
        #expect(await until { phone.page == "new" })
        await phone.say(3, [task("t4")])
        try phone.show("t4")
        phone.accounts.forget(phone.computer.id)
        #expect(phone.page == "new")
    }

    @Test func aStartedThreadTakesTheTabOnceItRuns() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        let sent = await phone.send()
        await phone.say(2, [task("t9", "waiting", thread: false)])
        #expect(phone.page == "new")
        await phone.say(3, [task("t9", "working")])
        try await sent.value
        #expect(phone.page == "t9")
        #expect(phone.storage.lastNewThread?.botId == "b1" && phone.storage.newThread == nil, "the next one starts from it")
    }

    @Test func aStartedThreadThatWaitsBehindOthersShowsThatItWaits() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        let sent = await phone.send(wait: .milliseconds(300))
        await phone.say(2, [task("t9", "waiting", thread: false)])
        try await sent.value
        #expect(phone.page == "t9")
    }

    @Test func aThreadStartedAndLeftIsThereOnTheWayBack() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        let sent = await phone.send()
        phone.accounts.leaveThreads()
        await phone.say(2, [task("t9", "working")])
        try await sent.value
        await phone.accounts.findThread()
        #expect(phone.page == "t9")
    }

    @Test func wordsTypedWhileAThreadStartsStayForTheNextOne() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect()
        await phone.remote.setAnswer("startThread", #"{"botId":"b1","taskId":"t9"}"#)
        phone.store.setComposerDraft("Then its tests", for: BotStore.newThreadDraft)
        let choice = NewThreadChoice(computerId: phone.computer.id, botId: "b1")
        try await phone.accounts.begin("Fix the login", as: choice, on: phone.store, setup: nil, wait: .zero)
        #expect(phone.store.composerDraft(for: BotStore.newThreadDraft) == "Then its tests")
    }

    @Test func aThreadPickedMeanwhileStaysInTheTab() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1"))
        let sent = await phone.send()
        try phone.show("t1")
        await phone.say(2, [task("t1"), task("t9", "working")])
        try await sent.value
        #expect(phone.page == "t1")
    }

    @Test func aNewThreadSaysWhoItIsWithInTheMiddleOnlyWhileThatHasRoomWhole() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect()
        // What the keyboard of a small phone leaves of its page.
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 476))
        window.rootViewController = UIHostingController(rootView: NewThread(computer: phone.computer.id).environment(phone.accounts))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        var rev = 1
        // How much of the page the bot's name stands in: all that changes as it gets another one.
        func named() async throws -> CGRect {
            var pages: [Picture] = []
            for name in ["Ada", "Moss"] {
                rev += 1
                await phone.say(rev, [], name: name)
                pages.append(await .settled(of: window))
            }
            return try #require(pages[0].difference(from: pages[1]))
        }
        let whole = try await named()
        #expect(whole.height > 60, "its choice over the box, and the middle of the page")
        phone.store.setComposerDraft((1...8).map(String.init).joined(separator: "\n"), for: BotStore.newThreadDraft)
        #expect(try await named().height < 30, "the choice alone")
        phone.store.setComposerDraft("", for: BotStore.newThreadDraft)
        #expect(try await named() == whole)
    }

    @Test func theListsButtonSpeaksForTheThreadsThatDontShow() async throws {
        let phone = Phone()
        defer { phone.close() }
        await phone.connect(task("t1", "needsYou", dot: "needsYou"), task("t2", dot: "unread"))
        let roster = [try #require(phone.accounts.item(phone.computer.id, botId: "b1"))]
        try phone.show("t1")
        #expect(phone.accounts.otherThreads(in: roster) == .unread)
        phone.accounts.startThread()
        #expect(phone.accounts.otherThreads(in: roster) == .needsYou)
    }
}
