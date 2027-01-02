import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A computer of the user's as the app has it: in one network with the `others`, each of whose `own` says whether it takes it for one of the user's.
@MainActor private final class Reached {
    let store: BotStore
    private let remote = FakeRemote(.ready(.direct))
    private let suite: String

    /// Its one bot is called Scout, as every other's here is.
    init(_ name: String, others: [(name: String, own: Bool)]) async {
        let (storage, suite) = context()
        self.suite = suite
        store = BotStore(computer: randomComputer(name), storage: storage) { [remote] _ in remote }
        let agents = #"[{"id":"scout","name":"Scout","kind":"codync","bot":"\#(name)-1"}]"#
        let me = #"{"name":"\#(name)","role":"owner","me":true,"online":true,"agents":\#(agents)}"#
        let rows = [me] + others.map { #"{"name":"\#($0.name)","role":"member","me":false,"online":true,"own":\#($0.own),"agents":[]}"# }
        let network = #"{"id":"network","key":"k","name":"home","computer":"\#(name)","role":"owner","computers":[\#(rows.joined(separator: ","))]}"#
        let hello = #""hostId":"\#(name)","name":"\#(name)","version":"3.0.0","os":"macos","backends":[],"rev":1,"groupsAcross":true,"network":{"joined":true,"networks":[\#(network)]}"#
        await remote.setHello("{\(hello)}")
        store.setActive(true)
        #expect(await until { await self.remote.subscribed })
        await remote.emit(#"{"type":"hello",\#(hello)}"#)
        await remote.emit(botEvent("\(name)-1", name: "Scout", rev: 1))
        #expect(await until { self.store.bot("\(name)-1") != nil && self.store.connection == .online && self.store.hostName == name })
    }

    func sleep() async {
        await remote.set(.hostOffline(lastSeen: nil))
        #expect(await until(10) { self.store.connection != .online })
    }

    func retire() {
        store.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }
}

@MainActor @Suite(.serialized) struct NewGroupPlanTests {
    private func plan(_ computers: [Reached], picked: [String] = [], chosen: String? = nil) -> NewGroupPlan {
        let offer = NewGroupOffer(stores: computers.map(\.store), asked: [:])
        let id = { (name: String) in offer.places.first { $0.computer.name == name }?.bots.first?.id }
        return NewGroupPlan(offer, picked: picked.compactMap(id), chosen: offer.places.first { $0.computer.name == chosen }?.id)
    }

    @Test func theComputerIsOneOfThePickedBots() async {
        let names = ["mini", "book", "desk"]
        var all: [Reached] = []
        for name in names { await all.append(Reached(name, others: names.filter { $0 != name }.map { ($0, true) })) }
        defer { all.forEach { $0.retire() } }
        #expect(plan(all).offer.places.map(\.computer.name) == names, "every computer's bots are offered from the start")
        #expect(plan(all).home.computer == nil)

        let one = plan(all, picked: ["book"])
        #expect(one.home.options.map(\.name) == ["book"])
        #expect(one.members.own == ["book-1"] && one.members.remote.isEmpty)

        // The bots are of one name: each goes by its id on its own computer, and by its address on the other's.
        let two = plan(all, picked: ["book", "mini"])
        #expect(two.home.options.map(\.name) == ["book", "mini"], "the menu leaves out the computer nobody was picked from")
        #expect(two.members.own == ["book-1"] && two.members.remote == ["scout@mini.home"])
        let other = plan(all, picked: ["book", "mini"], chosen: "mini")
        #expect(other.members.own == ["mini-1"] && other.members.remote == ["scout@book.home"])

        #expect(plan(all, picked: ["mini"]).home.options.map(\.name) == ["mini"], "one unpicked takes its computer out of the menu")
    }

    @Test func whoCantJoinThePickedOnesIsBackOnceNobodyIsPicked() async {
        let all = await [Reached("mini", others: [("book", false)]), Reached("book", others: [("mini", true)])]
        defer { all.forEach { $0.retire() } }
        #expect(plan(all).bars.isEmpty)
        let one = plan(all, picked: ["mini"])
        #expect(Array(one.bars.values) == [.account(computer: "mini", other: "book")])
        #expect(one.barriers == [.account])
        #expect(one.home.computer?.name == "mini", "the one picked still makes a group")
    }

    @Test func aComputerThatIsAwayIsNotCalledAStranger() async {
        let all = await [Reached("mini", others: [("book", true)]), Reached("book", others: [("mini", true)])]
        defer { all.forEach { $0.retire() } }
        await all[1].sleep()
        let both = plan(all, picked: ["book", "mini"])
        #expect(both.bars.isEmpty && both.home.bar == nil)
        #expect(both.home.options.map(\.live) == [false, true], "it is offered as offline")
        #expect(both.home.computer?.name == "mini", "the group goes to the next that can have it")
        let asleep = plan(all, picked: ["book"])
        #expect(asleep.home.computer?.live == false && asleep.barriers == [.offline])
    }

    /// It would take its rows with it, and what is picked there.
    @Test func theBotsOfAComputerOnlyOthersKnowStayWhileOneOfTheseIsAway() async throws {
        let all = await [Reached("mini", others: [("book", true), ("desk", true)]), Reached("book", others: [("mini", true), ("desk", true)])]
        defer { all.forEach { $0.retire() } }
        let ids = all.map(\.store.computer.id)
        func offer(mini: [String] = ["Scout"], book: [String] = []) throws -> NewGroupOffer {
            let named = { (name: String) in try JSONDecoder().decode(GroupCandidate.self, from: Data(#"{"id":"\#(name)@desk","name":"\#(name)","computer":"desk","online":true}"#.utf8)) }
            return try NewGroupOffer(stores: all.map(\.store), asked: [ids[0]: mini.map(named), ids[1]: book.map(named)])
        }
        #expect(try offer().asks == ids, "either can say who is there")
        let desk = try #require(offer().places.last?.bots.first?.id)
        #expect(try offer(mini: []).choices([desk]).isEmpty, "nobody said it")
        #expect(try offer(book: ["Editor"]).places.last?.bots.map(\.face.name) == ["Scout"])

        await all[0].sleep()
        #expect(try offer().places.map(\.computer.name) == ["mini", "book", "desk"])
        #expect(try offer().choices([desk]).map(\.id) == [desk])
        #expect(try offer().asks == [ids[1]], "who is away can't be asked")
        #expect(try offer(book: ["Editor"]).places.last?.bots.map(\.face.name) == ["Editor"], "what mini said can be old")
    }

    /// Its name gets a line under it then. The larger sizes keep no room for that one (`GroupRowTests`).
    @Test(arguments: [DynamicTypeSize.large, .xxxLarge]) func noRowMovesAsAComputerFallsAsleep(size: DynamicTypeSize) async throws {
        let all = await [Reached("mini", others: [("book", true)]), Reached("book", others: [("mini", true)])]
        defer { all.forEach { $0.retire() } }
        /// Where the last row of the page is: the faces, the name and the computer come before the members, which are mini, its bot, book and its bot.
        func last() async -> CGRect? {
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 3000))
            defer { window.isHidden = true }
            window.rootViewController = UIHostingController(rootView: NewGroupView(stores: all.map(\.store)).dynamicTypeSize(size))
            window.makeKeyAndVisible()
            var row: CGRect?
            #expect(await until(10) {
                window.layoutIfNeeded()
                guard let list = window.first(UICollectionView.self), list.numberOfSections == 4, list.numberOfItems(inSection: 3) == 4 else { return false }
                row = list.layoutAttributesForItem(at: IndexPath(item: 3, section: 3))?.frame
                return (row?.minY ?? 0) > 0
            })
            return row
        }
        let awake = try #require(await last())
        await all[1].sleep()
        let asleep = await last()
        #expect(asleep == awake)
    }

    /// From nothing picked to a group that can't be made, and one whose computer fell asleep.
    @Test(arguments: [DynamicTypeSize.large, .accessibility5]) func noRowMovesAsTheComputerIsDecided(size: DynamicTypeSize) async throws {
        let book = "MacBook Pro in the kitchen"
        let all = await [Reached("mini", others: [(book, true)]), Reached(book, others: [("mini", true)])]
        let strangers = await [Reached("mini", others: []), Reached(book, others: [])]
        defer { (all + strangers).forEach { $0.retire() } }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 3000))
        defer { window.isHidden = true }
        func height(_ plan: NewGroupPlan) async -> CGFloat? {
            let page = List {
                GroupComputerSection(plan: plan, chosen: .constant(nil))
                Section { Text(verbatim: "Scout") }
            }
            window.rootViewController = UIHostingController(rootView: page.listStyle(.insetGrouped).dynamicTypeSize(size))
            window.makeKeyAndVisible()
            var top: CGFloat?
            #expect(await until(10) {
                window.layoutIfNeeded()
                top = window.first(UICollectionView.self)?.layoutAttributesForItem(at: IndexPath(item: 0, section: 1))?.frame.minY
                return (top ?? 0) > 0
            })
            return top
        }
        let empty = try #require(await height(plan(all)))
        for picked in [["mini"], [book], ["mini", book]] {
            let top = await height(plan(all, picked: picked))
            #expect(top == empty, "with \(picked) picked")
        }
        let refused = plan(strangers, picked: ["mini", book])
        #expect(refused.home.computer == nil)
        let stopped = await height(refused)
        #expect(stopped == empty)

        await all[1].sleep()
        let asleep = plan(all, picked: ["mini", book], chosen: book)
        #expect(asleep.home.computer?.live == false)
        let away = await height(asleep)
        #expect(away == empty)
    }

    /// Where a tap on a dimmed bot leads, on a screen that shows a part of the page only.
    @Test(arguments: [DynamicTypeSize.large, .accessibility5]) func whyABotCantJoinComesIntoSight(size: DynamicTypeSize) async {
        let all = await [Reached("mini", others: [("book", false)]), Reached("book", others: [("mini", true)])]
        defer { all.forEach { $0.retire() } }
        let plan = plan(all, picked: ["mini"])
        let page = ScrollViewReader { page in
            GroupPage(faces: []) { NewGroupMembers(plan: plan, toggle: { _ in }, showNotes: {}) }
                .onAppear { page.showNotes(under: plan.offer) }
        }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 300))
        defer { window.isHidden = true }
        window.rootViewController = UIHostingController(rootView: page.dynamicTypeSize(size))
        window.makeKeyAndVisible()
        #expect(await until(10) {
            window.layoutIfNeeded()
            let notes = UICollectionView.elementKindSectionFooter
            guard let list = window.first(UICollectionView.self), list.numberOfSections == 2,
                  let why = list.layoutAttributesForSupplementaryElement(ofKind: notes, at: IndexPath(item: 0, section: 1))?.frame else { return false }
            return why.height > 0 && list.bounds.contains(CGPoint(x: why.midX, y: why.minY + 40))
        })
    }
}
