import CodyncKit
import SwiftUI

/// An agent the bot runs besides its own (its threads', dreaming's): its login and model picked in place, as the
/// bot's own. `onAgentChange` moves it to another agent or login.
struct AgentStepRow: View {
    let title: String
    @Binding var agent: BotFallback
    /// The saved bot: the logins resting.
    let bot: Bot?
    let onAgentChange: (AgentLogin) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        Field(title) {
            AgentModelPicker(backend: agent.backend, loginProfile: agent.loginProfile, selection: $agent.model, options: $agent.modelOptions,
                             agents: model.loginSeats(model.hello?.backends ?? [], on: agent.login),
                             onAgentChange: onAgentChange,
                             restLine: bot?.rest(of: agent.login).map { L10n.tr($0.line) })
        }
    }
}
