import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// One computer's bots as the Bots list moves them (`MergedRoster`, as with every computer's).
@MainActor private func ref(_ store: BotStore, _ id: String) -> BotReference {
    BotReference(accountId: nil, computerId: store.computer.id, botId: id)
}

@MainActor private func list(_ store: BotStore) -> [RosterItem] {
    store.roster.map { RosterItem(ref: ref(store, $0.id), bot: $0, computer: store.computer) }
}

/// VoiceOver's Move up / Move down.
@MainActor private func move(_ store: BotStore, _ id: String, by offset: Int) {
    if let moved = MergedRoster.moving(ref(store, id), by: offset, in: list(store)) { store.reorder(moved.map(\.bot.id)) }
}

/// A drop where `order` (the rows on screen, top first) puts it.
@MainActor private func drop(_ store: BotStore, _ id: String, in order: [String]) {
    if let dropped = MergedRoster.dropping(ref(store, id), in: order.map { ref(store, $0) }, list: list(store)) {
        store.reorder(dropped.map(\.bot.id))
    }
}

@MainActor @Test func reorderingKeepsPinnedBotsOnTop() throws {
    let suite = "RosterOrderTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"), storage: storage) { _ in
        FakeRemote(.connecting)
    }
    defer { store.retire() }
    for (id, pinned, lastAt) in [("p", true, 0), ("a", false, 3), ("b", false, 2), ("c", false, 1)] {
        let json = #"{"id":"\#(id)","pinned":\#(pinned),"lastAt":\#(lastAt)}"#
        store.bots[id] = try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    }
    let order = { store.roster.map(\.id) }
    #expect(order() == ["p", "a", "b", "c"]) // Never arranged: recent activity.
    store.reorder(order()) // A drop in place: nothing to save or send.
    #expect(store.bots.values.allSatisfy { $0.position == 0 })
    store.reorder(["p", "c", "a", "b"])
    #expect(order() == ["p", "c", "a", "b"])
    move(store, "a", by: -1)
    #expect(order() == ["p", "a", "c", "b"])
    move(store, "a", by: -1) // An unpinned bot stays below the pinned ones.
    #expect(order() == ["p", "a", "c", "b"])
    store.reorder(["c", "p", "a", "b"]) // Dropped above a pinned bot: still listed below it.
    #expect(order() == ["p", "c", "a", "b"])
    // The lead is placed like any bot.
    store.bots["l"] = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"l","lead":true,"lastAt":0,"position":9}"#.utf8))
    #expect(order() == ["p", "c", "a", "b", "l"])
    move(store, "l", by: -1)
    #expect(order() == ["p", "c", "a", "l", "b"])
    store.reorder(["p", "l", "c", "a", "b"])
    #expect(order() == ["p", "l", "c", "a", "b"])
}

/// A bot as the host sends it.
private func rosterBot(_ id: String, pinned: Bool = false, lead: Bool = false, hidden: Bool = false, section: String? = nil,
                       unread: Int = 0, lastAt: Int = 0) throws -> Bot {
    var json: [String: Any] = ["id": id, "pinned": pinned, "lead": lead, "hidden": hidden, "unread": unread, "lastAt": lastAt]
    if let section { json["section"] = section }
    return try JSONDecoder().decode(Bot.self, from: JSONSerialization.data(withJSONObject: json))
}

/// A store holding `bots` that never connects; `done` retires it and drops its defaults.
@MainActor private func rosterStore(_ bots: [Bot]) -> (store: BotStore, done: () -> Void) {
    let suite = "RosterOrderTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"), storage: storage) { _ in
        FakeRemote(.connecting)
    }
    for item in bots { store.bots[item.id] = item }
    return (store, {
        store.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    })
}

@Test func sectionsListPinnedBotsThenSectionsByNameThenTheRest() throws {
    let roster = try [
        rosterBot("p", pinned: true, section: "Work"),
        rosterBot("w1", section: "Work", unread: 2),
        rosterBot("loose"),
        rosterBot("i", section: "İş"),
        rosterBot("h", section: "home"),
        rosterBot("w2", section: "Work", unread: 3),
    ]
    func shown(_ folded: Set<String>) -> [String] {
        RosterSection.lines(roster, folded: folded) { $0 }.map { line in
            switch line {
            case let .header(section): "\(section.folded ? "▸" : "▾") \(section.name) \(section.count) \(section.dot?.rawValue ?? "-")"
            case .label: "BOTS"
            case let .status(group, count): "\(group.rawValue) \(count)"
            case let .bot(item): item.id
            }
        }
    }
    // A pinned bot shows only on top; its section counts the rest.
    #expect(shown([]) == ["p", "▾ home 1 -", "h", "▾ İş 1 -", "i", "▾ Work 2 unread", "w1", "w2", "BOTS", "loose"])
    #expect(shown(["Work"]) == ["p", "▾ home 1 -", "h", "▾ İş 1 -", "i", "▸ Work 2 unread", "BOTS", "loose"])
    // A section only pinned bots are in has no heading, and with no heading no label.
    #expect(RosterSection.lines([roster[0], roster[2]], folded: []) { $0 }.count == 2)
    // The label needs a bot in no section too.
    #expect(RosterSection.lines([roster[1]], folded: []) { $0 }.count == 2)
}

@Test func aSectionWaitsOnTheUserWhileOneOfItsBotsDoes() throws {
    // Issue #366: its folded dot is amber over a bot's white one.
    var asking = try rosterBot("a", section: "Work", unread: 2)
    asking.dot = .needsYou
    let roster = try [asking, rosterBot("b", section: "Work", unread: 1), rosterBot("c", section: "Home")]
    let dots = RosterSection.lines(roster, folded: []) { $0 }.compactMap { line -> String? in
        if case let .header(section) = line { "\(section.name) \(section.dot?.rawValue ?? "-")" } else { nil }
    }
    #expect(dots == ["Home -", "Work needsYou"])
}

@MainActor @Test func theLeadSitsInItsSectionLikeAnyBot() throws {
    let (store, done) = try rosterStore([
        rosterBot("l", lead: true, section: "Work"), rosterBot("p", pinned: true, lastAt: 3),
        rosterBot("w", section: "Work", lastAt: 2), rosterBot("x", lastAt: 1),
    ])
    defer { done() }
    let lines = RosterSection.lines(store.roster, folded: []) { $0 }.map { line in
        switch line {
        case let .header(section): "▾ \(section.name) \(section.count)"
        case .label: "BOTS"
        case let .status(group, count): "\(group.rawValue) \(count)"
        case let .bot(bot): bot.id
        }
    }
    #expect(lines == ["p", "▾ Work 2", "w", "l", "BOTS", "x"])
    let lead = try #require(store.bots["l"]), p = try #require(store.bots["p"]), w = try #require(store.bots["w"])
    #expect(!lead.isRosterPeer(of: p) && lead.isRosterPeer(of: w))
}

@Test func sectionsSortTheSameWhateverOrderTheyComeIn() {
    // As the other clients sort them: lowercase first, unaccented first, digits one by one.
    for names in [["Work", "work", "Café", "Cafe", "Sprint 2", "Sprint 10"], ["Sprint 10", "Cafe", "work", "Sprint 2", "Café", "Work"]] {
        #expect(RosterSection.sorted(names) == ["Cafe", "Café", "Sprint 10", "Sprint 2", "work", "Work"])
    }
}

@Test func typedSectionNamesAreTrimmedAndCappedLikeTheHost() {
    #expect(RosterSection.name(typed: "") == nil)
    #expect(RosterSection.name(typed: " \n\t ") == nil)
    #expect(RosterSection.name(typed: "\u{1}\u{7F} ") == nil) // Control characters only.
    #expect(RosterSection.name(typed: "  Work ") == "Work")
    // 40 Unicode scalars, as the host counts them: "é" written as e + accent is two.
    let forty = String(repeating: "e\u{301}", count: 20)
    #expect(RosterSection.limited(forty) == forty)
    #expect(RosterSection.limited(forty + "x") == forty)
    #expect(RosterSection.limited("Work") == "Work")
}

@Test func aFoldedSectionRenamedOrRemovedHereTakesItsFoldAlong() {
    #expect(RosterSection.folds(["Home", "Work"], renaming: "Work", to: "Jobs") == ["Home", "Jobs"])
    #expect(RosterSection.folds(["Home"], renaming: "Work", to: "Jobs") == ["Home"]) // Unfolded: nothing changes.
    #expect(RosterSection.folds(["Home"], renaming: "Work", to: "Home") == ["Home"]) // Never unfolds the target.
    #expect(RosterSection.folds(["Home", "Work"], renaming: "Work", to: nil) == ["Home"]) // Removed: its name goes.
    #expect(RosterSection.folds(["Work"], renaming: "Work", to: "Home") == ["Home"]) // A merge folds the section it joins.
    #expect(RosterSection.folds(["Home", "Work"], renaming: "Work", to: "Home") == ["Home"])
}

@Test func aRefusedRenamePutsTheFoldsBackUnlessOneChangedMeanwhile() {
    let before: Set = ["Home", "Work"], moved: Set = ["Home", "Jobs"]
    #expect(RosterSection.folds(moved, refused: moved, before: before) == before)
    #expect(RosterSection.folds(["Jobs"], refused: moved, before: before) == ["Jobs"]) // "Home" unfolded meanwhile: kept.
}

@Test func aSectionsNameInAMenuShowsAsTheUserTypedIt() {
    let translate = { (_: String) in "Einstellungen" }
    #expect(MenuItem("Settings", verbatim: true) {}.shownTitle(translate) == "Settings") // A section named "Settings".
    #expect(MenuItem("Settings") {}.shownTitle(translate) == "Einstellungen") // The app's own Settings.
}

@MainActor @Test func aPickersNamesShowAsTheyAreAndItsOwnWordsInTheAppsLanguage() {
    func shown(verbatim: Bool) -> [String] {
        ChoicePicker(selection: .constant(1), options: [(1, "Work")], verbatim: verbatim).items.map { $0.shownTitle { _ in "Arbeit" } }
    }
    #expect(shown(verbatim: true) == ["Work"]) // A computer named "Work".
    #expect(shown(verbatim: false) == ["Arbeit"])
}

@MainActor @Test func sectionMenuListsEverySectionOnTheComputer() throws {
    let (store, done) = try rosterStore([
        rosterBot("a", section: "Work"), rosterBot("p", pinned: true, section: "Pinned"),
        rosterBot("h", hidden: true, section: "Hidden"), rosterBot("b", section: "Work"), rosterBot("c"),
    ])
    defer { done() }
    #expect(store.sections == ["Hidden", "Pinned", "Work"]) // Hidden and pinned bots keep theirs.
}

@MainActor @Test func hostActionsWaitForTheHostsAnswer() throws {
    let (store, done) = rosterStore([])
    defer { done() }
    // The host hasn't answered yet.
    #expect(!store.supportsSections && !store.supportsLeadChoice && !store.supportsQueueActions && !store.supportsReplyPart)
    #expect(!store.rewinds && !store.hasLibrary)
    store.hostVersion = HostVersion(version: VersionMismatch.minHost)
    #expect(store.supportsSections && store.supportsLeadChoice && store.supportsQueueActions && store.supportsReplyPart)
    #expect(store.rewinds && store.hasLibrary)
}

@MainActor @Test func aHostBelowMinHostOffersNoControlThatWouldFail() throws {
    let (store, done) = rosterStore([])
    defer { done() }
    store.hostVersion = HostVersion(version: "2.31.0")
    #expect(store.mismatch != nil)
    #expect(!store.hostSupported)
    #expect(!store.supportsSections && !store.supportsLeadChoice && !store.supportsQueueActions && !store.supportsReplyPart)
    #expect(!store.rewinds && !store.hasLibrary && !store.canRename)
}

@MainActor @Test func onlyAHostThatCanGoWithoutALeadOffersToRemoveIt() throws {
    let (store, done) = rosterStore([])
    defer { done() }
    #expect(!store.supportsLeadRemoval)
    store.hostVersion = HostVersion(version: VersionMismatch.minHost)
    #expect(!store.supportsLeadRemoval && store.supportsLeadChoice)
    store.hostVersion = HostVersion(version: BotStore.removeLeadHost)
    #expect(store.supportsLeadRemoval)
}

@MainActor @Test func removingTheLeadKeepsTheOneAnotherAppPicked() async throws {
    let (store, done) = try rosterStore([rosterBot("a", lead: true), rosterBot("b")])
    defer { done() }
    let leads = { store.bots.values.filter(\.lead).map(\.id) }
    let pickB = { store.bots["a"]?.lead = false; store.bots["b"]?.lead = true }
    let inMenu = try #require(store.bots["a"])
    store.connection = .unauthorized("No access") // Every call fails at once.
    store.removeLead(inMenu)
    #expect(leads().isEmpty)
    #expect(await until { leads() == ["a"] }, "a refusal gives the star back")

    store.lastError = nil
    store.removeLead(inMenu)
    pickB()
    #expect(await until { store.lastError != nil })
    #expect(leads() == ["b"], "a pick that came in before the refusal stays")

    store.lastError = nil
    store.removeLead(inMenu) // From a menu opened while a still led.
    #expect(leads() == ["b"])
    #expect(await until { store.lastError != nil })
    #expect(leads() == ["b"])
}

@MainActor @Test func aQueuedMessageTakenBackGoesAtOnceAndComesBackWhenRefused() async throws {
    let (store, done) = rosterStore([])
    defer { done() }
    let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"later","status":"queued"}"#.utf8))
    let entry = Entry(id: "q", seq: 1, botId: "b", rev: 1, kind: "user", turn: 1, data: data, createdAt: 1, updatedAt: 1)
    store.entries["b"] = [entry]
    store.connection = .unauthorized("No access") // Every call fails at once.
    store.unqueue(entry)
    #expect(store.chat("b").isEmpty)
    #expect(await until { store.chat("b").first?.isQueued == true })
    #expect(store.lastError != nil)
}

@MainActor @Test func aPressedOptionEntersTheChatOnceTheAgentReadIt() throws {
    let (store, done) = rosterStore([])
    defer { done() }
    let answer = { (status: String) in
        let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"Ship","status":"\#(status)","from":"decision"}"#.utf8))
        return Entry(id: "a", seq: 1, botId: "b", rev: 1, kind: "user", turn: 1, data: data, createdAt: 1, updatedAt: 1)
    }
    store.entries["b"] = [try answer("queued")]
    #expect(store.chat("b").isEmpty)
    store.entries["b"] = [try answer("sent")]
    #expect(store.chat("b").map(\.id) == ["a"])
}

@MainActor @Test func sectionChangesShowAtOnceAndUndoWhenRefused() async throws {
    let (store, done) = try rosterStore([rosterBot("a"), rosterBot("b", section: "Work"), rosterBot("c", section: "Home")])
    defer { done() }
    store.connection = .unauthorized("No access") // Every call fails at once.
    store.setSection(try #require(store.bots["a"]), to: "Work")
    #expect(store.bots["a"]?.section == "Work")
    #expect(await until { store.bots["a"]?.section == nil })
    #expect(store.lastError != nil)
    store.connection = .connecting // The next call waits for the link…
    let merge = Task { await store.renameSection(from: "Work", to: "Home") } // Onto a name in use: the two merge.
    #expect(await until { store.sections == ["Home"] })
    store.connection = .unauthorized("No access") // …which turns it away.
    #expect(await merge.value == false) // So this device's folds go back.
    #expect(store.bots["b"]?.section == "Work")
    #expect(store.bots["c"]?.section == "Home") // Already in "Home": the undo leaves it.
    #expect(await store.renameSection(from: "Home", to: nil) == false)
    #expect(store.bots["c"]?.section == "Home")
}

@MainActor @Test func aRefusedRenameKeepsWhatAnotherDeviceMovedMeanwhile() async throws {
    let (store, done) = try rosterStore([rosterBot("b", section: "Work"), rosterBot("c", section: "Work")])
    defer { done() }
    let rename = Task { await store.renameSection(from: "Work", to: "Jobs") } // Waits for the link (the store never connects).
    #expect(await until { store.sections == ["Jobs"] })
    store.bots["b"]?.section = "Home" // Another device moves one; then the computer turns the rename away.
    store.connection = .unauthorized("No access")
    #expect(await rename.value == false)
    #expect(store.bots["b"]?.section == "Home")
    #expect(store.bots["c"]?.section == "Work") // Still where the refused rename put it: taken back.
}

@MainActor @Test func aRefusedMoveKeepsWhatAnotherDeviceMovedMeanwhile() async throws {
    let (store, done) = try rosterStore([rosterBot("a")])
    defer { done() }
    store.setSection(try #require(store.bots["a"]), to: "Work") // Waits for the link.
    store.bots["a"]?.section = "Home" // Another device moves it; then the computer turns the move away.
    store.connection = .unauthorized("No access")
    #expect(await until { store.lastError != nil }) // The undo has run.
    #expect(store.bots["a"]?.section == "Home")
    #expect(store.pendingSectionMoves.isEmpty)
}

/// Bot "x" through `moves` shown one after another, then each refused in `order` (indices into
/// `moves`), as `BotStore` takes them back: where "x" ends up.
private func refused(_ moves: [SectionMove], in order: [Int]) -> String? {
    var pending = moves, section = moves.last?.to
    for i in order {
        let back = RosterSection.takeBack([moves[i].id], pending: &pending, sections: section.map { ["x": $0] } ?? [:])
        for (_, to) in back { section = to }
        pending.removeAll { $0.id == moves[i].id }
    }
    return section
}

@Test func refusedMovesInARowGoBackToWhereTheComputerHasTheBot() {
    let toHome = SectionMove(bot: "x", from: "Work", to: "Home"), toSide = SectionMove(bot: "x", from: "Home", to: "Side")
    #expect(refused([toHome, toSide], in: [0, 1]) == "Work") // In order: not left in Home.
    #expect(refused([toHome, toSide], in: [1, 0]) == "Work") // Out of order.
    #expect(refused([toHome, toSide], in: [0]) == "Side") // The later move went through.
    #expect(refused([toHome, toSide], in: [1]) == "Home") // The earlier one did.
    // A rename (Work → Jobs), then the bot moved on to Side; both refused, either way round.
    let rename = SectionMove(bot: "x", from: "Work", to: "Jobs"), toSideAfter = SectionMove(bot: "x", from: "Jobs", to: "Side")
    #expect(refused([rename, toSideAfter], in: [0, 1]) == "Work")
    #expect(refused([rename, toSideAfter], in: [1, 0]) == "Work")
    // Out of a section (nil) and into another, both refused.
    let out = SectionMove(bot: "x", from: "Work", to: nil), into = SectionMove(bot: "x", from: nil, to: "Side")
    #expect(refused([out, into], in: [0, 1]) == "Work")
}

@MainActor @Test func aRenameTheComputerTakesReportsIt() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"lastAt":1,"section":"Work"}}"#)
    #expect(await until { store.connection == .online })
    #expect(await store.renameSection(from: "Work", to: "Jobs")) // So a folded "Work" stays folded as "Jobs".
    #expect(await fake.calls.contains("renameSection"))
    #expect(store.bots["b1"]?.section == "Jobs")
}

@MainActor @Test func botsMoveOnlyAmongTheirPinStateAndSection() throws {
    let (store, done) = try rosterStore([
        rosterBot("p1", pinned: true, section: "Work", lastAt: 9), rosterBot("p2", pinned: true, lastAt: 8),
        rosterBot("w1", section: "Work", lastAt: 7), rosterBot("a", lastAt: 6),
        rosterBot("w2", section: "Work", lastAt: 5), rosterBot("b", lastAt: 4),
    ])
    defer { done() }
    let order = { store.roster.map(\.id) }
    let p1 = try #require(store.bots["p1"]), p2 = try #require(store.bots["p2"])
    let w1 = try #require(store.bots["w1"]), w2 = try #require(store.bots["w2"]), a = try #require(store.bots["a"])
    #expect(p1.isRosterPeer(of: p2)) // Pinned bots share the top, whatever their sections.
    #expect(!p1.isRosterPeer(of: w1))
    #expect(w1.isRosterPeer(of: w2))
    #expect(!w1.isRosterPeer(of: a)) // Another section: none.
    #expect(order() == ["p1", "p2", "w1", "a", "w2", "b"])
    move(store, "w2", by: -1) // Past "a", which is in no section: above w1.
    #expect(order() == ["p1", "p2", "w2", "a", "w1", "b"])
    move(store, "w2", by: -1) // Already first in Work.
    #expect(order() == ["p1", "p2", "w2", "a", "w1", "b"])
    drop(store, "a", in: ["p1", "p2", "w2", "b", "a", "w1"]) // Dropped below "b", among Work's bots.
    #expect(order() == ["p1", "p2", "w2", "b", "w1", "a"])
    drop(store, "w1", in: ["w1", "p1", "p2", "w2", "b", "a"]) // Above the pinned bots: first of Work.
    #expect(order() == ["p1", "p2", "w1", "b", "w2", "a"])
    drop(store, "p1", in: ["p2", "p1", "w1", "b", "w2", "a"])
    #expect(order() == ["p2", "p1", "w1", "b", "w2", "a"])
    drop(store, "w1", in: ["p2", "p1", "w1", "b", "a"]) // A bot of its section isn't on screen: nothing moves.
    #expect(order() == ["p2", "p1", "w1", "b", "w2", "a"])
}

/// The Hidden section lists the hidden bots by name, never the plain box or a shown bot, and folds until unfolded.
@MainActor @Test func hiddenSectionListsHiddenBotsByName() throws {
    let bot = { (json: String) in try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }
    let (store, done) = rosterStore([
        try bot(#"{"id":"z","name":"Zed","hidden":true}"#), try bot(#"{"id":"a","name":"alpha","hidden":true,"section":"Work"}"#),
        try bot(#"{"id":"s","name":"Shown"}"#), try bot(#"{"id":"box","plain":true,"hidden":true}"#),
        try bot(#"{"id":"s2","name":"Sprint 2","hidden":true}"#), try bot(#"{"id":"s10","name":"Sprint 10","hidden":true}"#),
    ])
    defer { done() }
    #expect(HiddenRoster.items([store], listed: [store], accountId: nil).map(\.bot.id) == ["a", "s10", "s2", "z"])
    #expect(!HiddenRoster.isOpen("mac", stored: ""))
    let opened = HiddenRoster.toggled("mac", stored: "")
    #expect(HiddenRoster.isOpen("mac", stored: opened) && !HiddenRoster.isOpen(MergedRoster.scope, stored: opened))
    #expect(!HiddenRoster.isOpen("mac", stored: HiddenRoster.toggled("mac", stored: opened)))
}
