import CodyncKit
import SwiftUI

// What a chat or thread runs on, in its message box (docs/features/agent-fallback.md): the chip names the agent, login
// and model actually running, with ↪ on a fallback and a dot once the head of its chain recovered; its panel opens on a
// status row saying why, with Switch back (and, for a thread the user picked an agent for, Follow the bot).

/// The model chip's label: ↪ on a fallback, the running agent's logo (with a dot once the head recovered), the login
/// profile it runs on and the model.
struct RunChipLabel: View {
    let registry: String
    /// The login profile's name; nil on the computer's own login.
    let account: String?
    let model: String
    let run: FallbackRun?
    /// Another permission mode was picked while a turn runs and waits for the next one: this says so.
    var waits: String?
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
            if let waits {
                Image(systemName: "clock")
                    .font(.system(size: 10, weight: .semibold))
                    .transition(.opacity)
                    .accessibilityLabel(waits)
            }
            if let account { Text(account).foregroundStyle(Palette.tertiary) }
            Text(model)
        }
        .animation(Motion.reduced(Motion.morph, reduceMotion), value: run)
        .animation(Motion.reduced(Motion.morph, reduceMotion), value: waits)
    }
}

/// The top of a message box's model panel while it runs on a fallback, or on a thread's own pick: the login it stands in
/// for (its agent's logo and login profile's initials, dimmed while it can't answer), why in short ("Usage limit · Resets
/// 3:00 PM"), and the ways back, under these words where they leave them too little room. VoiceOver reads the whole
/// sentence (`line`).
struct RunStatusRow: View {
    let text: String
    /// The quieter end of `text`: when the head resets, or that the next message goes back to it.
    var detail: String?
    /// The whole sentence ("Using Codex: Claude Code reached its usage limit, resets 3:00 PM"); nil: `text` says it all.
    var line: String?
    /// The login it stands in for.
    var head: RunStatusHead?
    /// Its symbol, on a row about something else than a login.
    var symbol: String?
    /// Switch back to the head of the chain.
    var back: (() -> Void)?
    /// Follow the bot: a thread drops its own pick.
    var follow: (() -> Void)?
    /// Use the bot's settings: a thread drops the permissions, Fast mode and compaction it keeps of its own.
    var useBot: (() -> Void)?
    /// Stop and apply now: the running turn goes on in the mode that waits.
    var applyMode: (() -> Void)?
    var identifier = "run-status"

    var body: some View {
        HStack(spacing: Space.s8) {
            if let head { head.accessibilityHidden(true) }
            if let symbol { Image(systemName: symbol).font(.footnote).foregroundStyle(Palette.secondary).accessibilityHidden(true) }
            WordsRow(spacing: Space.s8) {
                Text("\(Text(verbatim: text))\(Text(verbatim: detail.map { " · \($0)" } ?? "").foregroundStyle(Palette.tertiary))")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .accessibilityLabel(line ?? text)
            } beside: {
                WrapLayout(spacing: Space.s8, lineSpacing: Space.s6, fill: .greedy) { actions }
            }
        }
        .padding(.vertical, Space.s8)
        .padding(.leading, Space.s12)
        .padding(.trailing, Space.s8)
        .frame(minHeight: 44)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.xl))
        // As wide as the model rows under it, its text in line with theirs, and a gap above the list so its fill never
        // touches the one on the model in use.
        .padding(.horizontal, Space.s8)
        .padding(.vertical, Space.s8)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }

    @ViewBuilder private var actions: some View {
        if let back { action("Switch back", back) }
        if let follow { action("Follow the bot", follow) }
        if let useBot { action("Use the bot's settings", useBot) }
        if let applyMode { action("Stop and apply now", applyMode) }
    }

    private func action(_ title: String, _ run: @escaping () -> Void) -> some View {
        Button(L10n.tr(title), action: run).buttonStyle(.compactSecondary)
    }
}

/// A mode picked while a turn runs that the turn didn't take: it waits for the next one, unless the turn is stopped to
/// go on in it now (`apply`).
@MainActor struct WaitingMode {
    let waits: ModeWaits
    let apply: () -> Void

    /// "Accept edits applies from the next turn", the mode named as the agent's list (`catalog`) has it.
    static func line(_ waits: ModeWaits, catalog: AgentModels?) -> String {
        L10n.fill(L10n.tr("{mode} applies from the next turn"), ["mode": ModeChoice.choices(mode: waits.next, catalog: catalog).selected.shownLabel])
    }

    func row(_ catalog: AgentModels?) -> RunStatusRow {
        RunStatusRow(text: Self.line(waits, catalog: catalog), symbol: "clock", applyMode: apply, identifier: "mode-waits")
    }
}

/// The login a fallback stands in for, as the status row draws it: its agent's logo, with its login profile's initials
/// on a badge, dimmed until it can answer again.
struct RunStatusHead: View {
    let registry: String
    /// The login profile's initials; nil on the computer's own login.
    let badge: String?
    let back: Bool

    var body: some View {
        AgentIcon(registry: registry, size: 18)
            .overlay(alignment: .bottomTrailing) {
                if let badge {
                    Text(verbatim: badge)
                        .font(.mini.weight(.bold))
                        .foregroundStyle(Palette.background)
                        .padding(.horizontal, Space.s2)
                        .frame(minWidth: 14, minHeight: 12)
                        .background(Palette.text, in: RoundedRectangle(cornerRadius: Radius.xs))
                        .offset(x: 6, y: 4)
                }
            }
            .opacity(back ? 1 : 0.45)
            .padding(.trailing, badge == nil ? 0 : Space.s6)
    }
}

extension BotStore {
    /// The status row for `run` (a chat or thread on a fallback), with Switch back to its head.
    func runStatus(_ run: FallbackRun, offline: Bool = false, switchBack: @escaping () -> Void) -> RunStatusRow {
        let short = run.shortStatus()
        return RunStatusRow(text: [short.model, L10n.tr(short.reason)].compactMap(\.self).joined(separator: " · "),
                            detail: short.detail.map(filled),
                            line: filled(run.status(name: loginName)),
                            head: RunStatusHead(registry: agentRegistry(run.head.backend), badge: accountName(run.head).map(Self.initials),
                                                back: run.isBack()),
                            back: offline ? nil : switchBack)
    }

    /// The initials a login profile's badge shows ("Kevin Lee" → "KL"), as the desktop panel's rail draws them.
    static func initials(_ name: String) -> String {
        name.split(whereSeparator: { " @._-".contains($0) }).prefix(2).compactMap(\.first).map(String.init).joined().uppercased()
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

extension View {
    /// Has the computer give the model list of `pick`'s login, which the model chip this is on says its name and effort
    /// level from (`BotStore.chipName`), without waiting for a model panel to open. Until it comes the chip shows the
    /// model's id.
    func readsModelName(of pick: ThreadPick, from store: BotStore) -> some View {
        modifier(ModelNameReader(pick: pick, store: store))
    }
}

private struct ModelNameReader: ViewModifier {
    let pick: ThreadPick
    let store: BotStore
    @State private var models = AgentModelCatalog()

    private var key: String { models.key(store, backend: pick.login.backend, loginProfile: pick.login.loginProfile) }

    func body(content: Content) -> some View {
        content.task(id: key) {
            // A new thread's page opens before it knows the agent.
            guard !pick.login.backend.isEmpty else { return }
            await models.load(store, backend: pick.login.backend, loginProfile: pick.login.loginProfile, animation: nil)
        }
    }
}
