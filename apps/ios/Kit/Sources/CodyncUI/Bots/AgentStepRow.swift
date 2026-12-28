import CodyncKit
import SwiftUI

/// An agent the bot runs besides its own (its threads', dreaming's): its login and model picked in place, as the
/// bot's own. `onAgentChange` moves it to another agent or login. The threads' also carry their Fast mode, permissions
/// and compaction, in the card as the chat's are (`fastMode`, `mode`, `compaction`).
struct AgentStepRow: View {
    let title: String
    @Binding var agent: BotFallback
    /// The saved bot: the logins resting.
    let bot: Bot?
    let onAgentChange: (AgentLogin) -> Void
    var fastMode: Binding<Bool>?
    var mode: Binding<String?>?
    var compaction: Binding<CompactionThreshold>?
    @Environment(BotStore.self) private var model

    var body: some View {
        Field(title) {
            AgentModelPicker(backend: agent.backend, loginProfile: agent.loginProfile, selection: $agent.model, options: $agent.modelOptions,
                             fastMode: fastMode, bot: bot,
                             agents: model.loginSeats(model.hello?.backends ?? [], on: agent.login),
                             onAgentChange: onAgentChange,
                             restLine: bot?.rest(of: agent.login).map { L10n.tr($0.line) }, mode: mode, botId: mode == nil ? nil : bot?.id,
                             compaction: compaction)
        }
    }
}
