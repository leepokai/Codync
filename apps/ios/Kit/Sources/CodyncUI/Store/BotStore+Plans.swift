import CodyncKit
import Foundation

/// Plan threads (docs/plans/plan-threads.md): whether this computer has them, a plan's text, and the tasks a plan's
/// links and notices open.
public extension BotStore {
    /// Whether this computer opens plan threads (`/plan`, + → Plan, Plan first); false before hello or on older hosts.
    var startsPlans: Bool { hello?.planThreads == true }

    /// Plan task `taskId`'s plan: the latest, or `version`. Throws "no plan saved yet" before its first save
    /// (`PlanText.isNoPlanYet`).
    func readPlan(_ botId: String, taskId: String, version: Int? = nil) async throws -> PlanText {
        try await withLink(replay: true) { try await $0.readPlan(botId: botId, taskId: taskId, version: version) }
    }

    /// `botId`'s task `taskId` as the app has it: in its bot's `work`, else among the older threads paged in.
    func task(_ taskId: String, of botId: String) -> WorkTask? {
        bots[botId]?.work.first { $0.id == taskId } ?? olderThreads.task(taskId, of: botId)
    }

    /// `task`'s links to the work started from it, or to the plan it started from, among its bot's tasks.
    func planLinks(_ task: WorkTask, of botId: String) -> PlanLinks {
        let older = olderThreads.byBot[botId] ?? []
        return PlanLinks(task, work: (bots[botId]?.work ?? []) + older)
    }
}
