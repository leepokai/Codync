import CodyncKit
import Foundation
import Testing

/// The thread list open under a finger: rows keep their places, whatever becomes of their threads.
struct ThreadPlacesTests {
    private func work(_ id: String, _ status: WorkTask.Status = .done, at: Int64, folder: String? = nil) -> WorkTask {
        WorkTask(id: id, title: id, status: status, createdAt: at, folder: folder)
    }

    private func list(_ grouping: ThreadGrouping = .none, _ work: WorkTask...) throws -> ThreadSections<Bot> {
        var bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b1","name":"Ada","cwd":"/a"}"#.utf8))
        bot.work = work
        return ThreadSections([bot], grouping: grouping, key: \.id, computer: { _ in "Mac" }, bot: \.self)
    }

    private func rows(_ items: [ThreadSections<Bot>.Item]) -> String { items.map(\.task.id).joined() }

    @Test func aThreadThatNeedsYouSaysSoWhereItStands() throws {
        let held = try list(.none, work("a", at: 1), work("b", .working, at: 2), work("c", at: 3))
        let now = try list(.none, work("a", at: 1), work("b", .needsYou, at: 2), work("c", at: 3))
        #expect(rows(now.needsYou) == "b", "its own order puts it on top")
        let shown = now.inPlaces(of: held)
        #expect(shown.needsYou.isEmpty && rows(shown.recent) == "cba")
        #expect(shown.recent.first { $0.task.id == "b" }?.task.status == .needsYou)
    }

    @Test func aNewThreadWaitsWhileOlderOnesComeAtTheEnd() throws {
        let held = try list(.folder, work("a", at: 5), work("b", at: 6, folder: "/x"))
        let now = try list(.folder, work("new", at: 9), work("newer", at: 8, folder: "/x"), work("a", at: 5), work("b", at: 6, folder: "/x"),
                           work("c", at: 2), work("d", at: 1, folder: "/x"), work("e", at: 3, folder: "/y"))
        let shown = now.inPlaces(of: held)
        #expect(rows(shown.recent) == "ac")
        #expect(shown.groups.map { "\($0.title):\(rows($0.rows))" } == ["x:bd", "y:e"])
    }

    @Test func aThreadThatIsGoneLeavesTheListWithItsHeading() throws {
        let held = try list(.status, work("a", .working, at: 1), work("b", at: 2), work("c", at: 3))
        let shown = try list(.status, work("b", at: 2), work("c", at: 3)).inPlaces(of: held)
        #expect(shown.byStatus.map { "\($0.group.rawValue):\(rows($0.rows))" } == ["rest:cb"])
    }

    @Test func aListOpenedBeforeItsThreadsCameShowsThem() throws {
        #expect(rows(try list(.none, work("a", at: 1)).inPlaces(of: try list()).recent) == "a")
    }
}
