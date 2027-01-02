import CodyncKit
import Foundation

/// Plan threads (docs/features/plan-threads.md): whether this computer has them, a plan's text, and the tasks a plan's
/// links and notices open.
public extension BotStore {
    /// Whether this computer opens plan threads (`/plan`, + → Plan); false before hello or on older hosts.
    var startsPlans: Bool { hello?.planThreads == true }

    /// Plan task `taskId`'s plan: the latest, or `version`. Throws "no plan saved yet" before its first save
    /// (`PlanText.isNoPlanYet`).
    func readPlan(_ botId: String, taskId: String, version: Int? = nil) async throws -> PlanText {
        try await withLink(replay: true) { try await $0.readPlan(botId: botId, taskId: taskId, version: version) }
    }

    /// `botId`'s task `taskId` as the app has it: in its bot's `work`, else among the older threads paged in.
    func task(_ taskId: String, of botId: String) -> WorkTask? { heldTask(of: botId) { $0.id == taskId } }

    internal func heldTask(of botId: String, where matches: (WorkTask) -> Bool) -> WorkTask? {
        bots[botId]?.work.first(where: matches) ?? olderThreads.task(of: botId, where: matches)
    }

    /// `task`, else looked for among the computer's older threads: a chat's row may open a thread long past its bot's
    /// `work`. nil once it is gone, or on a host that keeps none.
    func findTask(_ taskId: String, of botId: String) async throws -> WorkTask? {
        try await findTask(of: botId) { $0.id == taskId }
    }

    /// The first of `botId`'s tasks that `matches`, looked for the same way.
    func findTask(of botId: String, where matches: (WorkTask) -> Bool) async throws -> WorkTask? {
        if let held = heldTask(of: botId, where: matches) { return held }
        let generation = olderThreadsGeneration
        var before: Int64?
        while hello?.threadKeepDays != nil {
            let asked = before
            let page = try await withLink(replay: true) { try await $0.olderThreads(before: asked, of: botId) }
            // The computer deleted old threads meanwhile: this page may hold one that went.
            guard generation == olderThreadsGeneration else { return try await findTask(of: botId, where: matches) }
            if let found = page.threads.first(where: { matches($0.task) }) { return found.task }
            before = page.threads.compactMap(\.task.endedAt).min()
            guard page.more, before != nil, before != asked else { return nil }
        }
        return nil
    }

    /// `task`'s links to the work started from it, or to the plan it started from, among its bot's tasks.
    func planLinks(_ task: WorkTask, of botId: String) -> PlanLinks {
        let older = olderThreads.byBot[botId] ?? []
        return PlanLinks(task, work: (bot(botId)?.work ?? []) + older)
    }
}
