import CodyncKit
@testable import CodyncUI
import Foundation
import Testing

/// What can be done to a thread, in its page's ⋯.
@MainActor @Suite struct ThreadMenuTests {
    private func items(_ task: WorkTask, openChat: @escaping () -> Void = {}) throws -> [MenuItem] {
        var bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Bot","rev":1}"#.utf8))
        bot.work = [task]
        return ThreadMenu(task: task, bot: bot, home: "", enabled: true, routineRunsTalk: true, openChat: openChat, details: {},
                          openPull: { _ in }, act: { _ in }).items
    }

    @Test func itLeadsToTheBotsChatAndHasTryAgainAfterAFailure() throws {
        var opened = false
        let rows = try items(WorkTask(id: "w", title: "w", status: .failed)) { opened = true }
        #expect(rows.map(\.title) == ["Open chat", "Details", "Try again", "Copy title", "Drop"])
        rows[0].action()
        #expect(opened)
    }

    @Test func howMuchOfThePlanIsUsedStandsInTheBarNotInIt() throws {
        var task = WorkTask(id: "w", title: "w", status: .done)
        task.plan = PlanRing(id: "seven_day", label: "Weekly", percent: 42, level: .low)
        #expect(try items(task).map(\.title) == ["Open chat", "Details", "Copy title", "Drop"])
    }
}
