import CodyncKit
import SwiftUI

// What a chat or thread runs on, in its message box (docs/features/agent-fallback.md): the chip names the agent, login
// and model actually running, with ↪ on a fallback and a dot once the head of its chain recovered; its panel opens on a
// status row saying why, with Switch back (and, for a thread the user picked an agent for, Follow the bot).


/// A compact run label with its model catalog loading while it shows: the catalog's display name and the reasoning level in use.
struct RunModelLabel<Content: View>: View {
    let login: AgentLogin
    let model: String?
    let options: [String: String]
    @ViewBuilder let content: (String) -> Content
    @Environment(BotStore.self) private var store
    @State private var models = AgentModelCatalog()

    var body: some View {
        content(AgentModels.runLabel(models.catalog, model: model, options: options, defaultName: L10n.tr("Default"), defaultModelName: L10n.tr("Default · {name}")))
            .task(id: models.key(store, backend: login.backend, loginProfile: login.loginProfile)) {
                await models.load(store, backend: login.backend, loginProfile: login.loginProfile, animation: nil)
            }
    }
}

/// The model chip's label: ↪ on a fallback, the running agent's logo (with a dot once the head recovered), the login
/// profile it runs on and the model.
struct RunChipLabel: View {
    let registry: String
    /// The login profile's name; nil on the computer's own login.
    let account: String?
    let model: String
    let run: FallbackRun?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ChipLabel {
            if run != nil {
                Image(systemName: "arrow.turn.down.right")
                    .font(.system(size: 10, weight: .semibold))
                    .transition(.opacity)
                    .accessibilityLabel(L10n.tr("On a fallback"))
            }
            AgentIcon(registry: registry, size: 14)
                .overlay(alignment: .topTrailing) {
                    if run?.headBack == true {
                        Circle()
                            .fill(Palette.accentFill)
                            .frame(width: 6, height: 6)
                            .offset(x: 3, y: -3)
                            .transition(.scale.combined(with: .opacity))
                            .accessibilityLabel(L10n.tr("Recovered"))
                    }
                }
            if let account { Text(account).foregroundStyle(Palette.tertiary) }
            Text(model)
        }
        .animation(Motion.reduced(Motion.morph, reduceMotion), value: run)
    }
}

/// The top of a message box's model panel while it runs on a fallback, or on a thread's own pick: why, and the way back.
struct RunStatusRow: View {
    let text: String
    /// "Switch back to Claude Code".
    var back: (title: String, action: () -> Void)?
    /// Follow the bot: a thread drops its own pick.
    var follow: (() -> Void)?
    /// Use the bot's settings: a thread drops the permissions, Fast mode and compaction it keeps of its own.
    var useBot: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(text)
                .font(.footnote)
                .foregroundStyle(Palette.text)
                .fixedSize(horizontal: false, vertical: true)
            if back != nil || follow != nil || useBot != nil {
                // Wraps onto a second line where a row has more than fits.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) { actions }
                    VStack(alignment: .leading, spacing: 8) { actions }
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 20))
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("run-status")
    }

    @ViewBuilder private var actions: some View {
        if let back { Button(back.title, action: back.action).buttonStyle(.secondary) }
        if let follow { Button(L10n.tr("Follow the bot"), action: follow).buttonStyle(.secondary) }
        if let useBot { Button(L10n.tr("Use the bot's settings"), action: useBot).buttonStyle(.secondary) }
    }
}

extension BotStore {
    /// The status row for `run` (a chat or thread on a fallback), with Switch back to its head.
    func runStatus(_ run: FallbackRun, offline: Bool = false, switchBack: @escaping () -> Void) -> RunStatusRow {
        RunStatusRow(text: filled(run.status(name: loginName)),
                     back: offline ? nil : (switchBackTitle(run), switchBack))
    }

    /// A thread row's Switch back while `task`'s thread runs on a fallback; nil on the head of its chain.
    func switchBack(of task: WorkTask, botId: String) -> (title: String, action: () -> Void)? {
        guard let run = task.fallbackRun else { return nil }
        return (switchBackTitle(run), { self.switchBack(botId, taskId: task.id) })
    }

    /// "Switch back to Claude Code (Work)".
    private func switchBackTitle(_ run: FallbackRun) -> String {
        L10n.fill(L10n.tr("Switch back to {agent}"), ["agent": loginName(run.head, own: run.on.backend == run.head.backend)])
    }

    /// What the chip calls the login profile `login` runs on; nil on the computer's own login.
    func accountName(_ login: AgentLogin) -> String? {
        guard let id = login.loginProfile else { return nil }
        return hello?.backends.first { $0.id == login.backend }?.loginProfiles?.first { $0.id == id }?.name
    }
}
