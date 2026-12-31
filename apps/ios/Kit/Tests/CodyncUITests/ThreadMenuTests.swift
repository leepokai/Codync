import CodyncKit
@testable import CodyncUI
import Foundation
import Testing

/// What can be done to a thread, in its page's ⋯.
@MainActor @Suite struct ThreadMenuTests {
    private func items(_ task: WorkTask, usage: @escaping () -> Void = {}) throws -> [MenuItem] {
        var bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Bot","rev":1}"#.utf8))
        bot.work = [task]
        return ThreadMenu(task: task, bot: bot, home: "", enabled: true, routineRunsTalk: true, openChat: {}, details: {}, usage: usage,
                          openPull: { _ in }, act: { _ in }).items
    }

    @Test func whatThePagesBarHasNoRoomForIsInItHowMuchOfThePlanIsUsedOnUsage() throws {
        var failed = WorkTask(id: "w", title: "w", status: .failed)
        failed.plan = PlanRing(label: "Weekly", percent: 42)
        var opened = false
        let rows = try items(failed) { opened = true }
        #expect(rows.map(\.title) == ["Open chat", "Details", "Usage", "Try again", "Copy title", "Drop"])
        let usage = try #require(rows.first { $0.title == "Usage" })
        usage.action()
        #expect(usage.detail == failed.plan?.line() && opened)
    }

    @Test func withoutAReadingOfItsPlanThereIsNoUsage() throws {
        let rows = try items(WorkTask(id: "w", title: "w", status: .done))
        #expect(rows.map(\.title) == ["Open chat", "Details", "Copy title", "Drop"])
    }
}
