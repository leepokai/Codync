import CodyncKit
@testable import CodyncUI
import Foundation
import Testing

/// Which chat the Bots tab opens where none was chosen yet.
@MainActor @Suite struct FirstBotTests {
    private let first = randomComputer("First")
    private let second = randomComputer("Second")
    private let remotes = [FakeRemote(.ready(.direct)), FakeRemote(.ready(.direct))]

    /// A phone with both computers, on their `remotes`.
    private func phone(_ storage: SharedStore.Context) -> AccountStore {
        storage.computers = [first, second]
        let links = [first.id: remotes[0], second.id: remotes[1]]
        return AccountStore(storage: storage, cloud: nil) { computer in
            BotStore(computer: computer, storage: storage) { _ in links[computer.id]! }
        }
    }

    private func bot(_ id: String, rev: Int, pinned: Bool = false, createdAt: Int64 = 1) -> String {
        #"{"type":"bot","rev":\#(rev),"bot":{"id":"\#(id)","name":"\#(id)","rev":\#(rev),"lastAt":\#(rev),"pinned":\#(pinned),"createdAt":\#(createdAt)}}"#
    }

    private func hello(rev: Int) -> String { #"{"type":"hello","hostId":"h1","rev":\#(rev),"catchUp":\#(rev)}"# }

    @Test func itIsTheListsFirstHoweverTheBotsArrive() async {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let accounts = phone(storage)
        defer { accounts.retire() }
        let shown = Set(accounts.computers.map(\.id))
        for remote in remotes { #expect(await until { await remote.subscribed }) }

        // The second computer is done while the first still sends: its bot isn't the list's first.
        await remotes[1].emit(hello(rev: 1))
        await remotes[1].emit(bot("mini", rev: 1))
        await remotes[0].emit(hello(rev: 2))
        await remotes[0].emit(bot("old", rev: 1))
        #expect(await until { accounts.roster.count == 2 })
        #expect(accounts.awaitsBots && accounts.firstBot(of: shown) == nil, "the first computer has another")
        #expect(accounts.store(for: second.id)?.awaitsBots == false, "each computer's heading goes by its own bots")
        #expect(accounts.awaitsBots(of: [first.id]))
        #expect(!accounts.awaitsBots(of: [second.id]), "the first computer is left out of the list")
        #expect(accounts.firstBot(of: [second.id])?.botId == "mini")

        await remotes[0].emit(bot("new", rev: 2))
        #expect(await until { !accounts.awaitsBots })
        #expect(accounts.firstBot(of: shown)?.botId == "new")

        // As one list, another computer's bot can lead it.
        let mini = ["\(second.id)/mini", "\(first.id)/new", "\(first.id)/old"].joined(separator: "\n")
        #expect(accounts.firstBot(of: shown, merged: mini)?.botId == "mini")
        #expect(accounts.firstBot(of: shown, merged: "")?.botId == "new")

        // A pinned bot stands above the other computers' too.
        await remotes[1].emit(bot("mini", rev: 2, pinned: true))
        #expect(await until { accounts.firstBot(of: shown)?.botId == "mini" })
    }

    /// A write no event carries (a memory file, a prune) leaves a computer's rev ahead of all it sends.
    @Test func aComputerWithoutBotsIsWaitedForOnlyUntilItSentAllItHas() async {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let accounts = phone(storage)
        defer { accounts.retire() }
        for remote in remotes {
            #expect(await until { await remote.subscribed })
            await remote.emit(#"{"type":"hello","hostId":"h1","rev":9,"catchUp":1}"#)
        }
        #expect(await until { accounts.computers.allSatisfy { accounts.store(for: $0.id)?.connection == .online } })
        #expect(accounts.awaitsBots, "one more event is on its way")

        for remote in remotes { await remote.emit(#"{"type":"icons","icons":{},"iconsRevision":0}"#) }
        #expect(await until { !accounts.awaitsBots })
        #expect(accounts.roster.isEmpty)
    }

    @Test func aComputerThatDoesntAnswerIsntWaitedFor() async {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        await remotes[0].set(.hostOffline(lastSeen: nil))
        let accounts = phone(storage)
        defer { accounts.retire() }
        #expect(await until { await remotes[1].subscribed })
        await remotes[1].emit(hello(rev: 1))
        await remotes[1].emit(bot("mini", rev: 1))
        #expect(await until(4) { accounts.firstBot(of: Set(accounts.computers.map(\.id)))?.botId == "mini" })

        // Nor while it is tried again: the page would come and go with every attempt.
        let store = accounts.store(for: first.id)
        await remotes[0].set(.connecting)
        #expect(await until { store?.connection == .connecting })
        #expect(!accounts.awaitsBots)
        store?.listedEmpty()
        #expect(store?.listedEmptyAt == nil, "nobody can know which bots it has")
        await remotes[0].set(.ready(.direct))
        #expect(await until { await remotes[0].subscribed })
        await remotes[0].emit(hello(rev: 1))
        #expect(await until { store?.connection == .online })
        #expect(accounts.awaitsBots, "it answered: its bots are on their way")
    }

    /// What counts as the bug of a list that didn't wait (`bot_list_empty_early`), however it came to say so.
    @Test func noBotsYetWasTooEarlyOnlyWhenTheBotWasThereByThen() async {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let accounts = phone(storage)
        defer { accounts.retire() }
        for remote in remotes { #expect(await until { await remote.subscribed }) }
        let (had, made) = (accounts.store(for: first.id), accounts.store(for: second.id))
        for store in [had, made] { store?.listedEmpty() }
        for remote in remotes { await remote.emit(hello(rev: 1)) }

        await remotes[0].emit(bot("old", rev: 1))
        await remotes[1].emit(bot("new", rev: 1, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000)))
        #expect(await until { accounts.roster.count == 2 })
        #expect(had?.listedEmptyAt == nil, "counted, once")
        #expect(made?.listedEmptyAt != nil, "the first bot, made since")
    }

    @Test func botsKeptFromAnEarlierLaunchAreEnough() async {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let before = phone(storage)
        for remote in remotes {
            #expect(await until { await remote.subscribed })
            await remote.emit(hello(rev: 1))
            await remote.emit(bot("kept", rev: 1))
        }
        #expect(await until { before.roster.count == 2 })
        for id in [first.id, second.id] { before.store(for: id)?.saveCache() }
        BackgroundWrite.flush()
        before.retire()

        // Neither computer has said anything to this launch.
        let after = phone(storage)
        defer { after.retire() }
        #expect(after.firstBot(of: Set(after.computers.map(\.id))) == BotReference(accountId: storage.accountID, computerId: first.id, botId: "kept"))
    }
}
