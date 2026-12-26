import CodyncKit
import SwiftUI

/// An agent in a settings card (the bot's own, a fallback, the threads', dreaming's), as the desktop's row: its logo,
/// dimmed while its login can't answer, and its name, with the login, the model and its effort on a quieter line under
/// it, how it stands at the right ("In use", "Resets 4:10 PM") and a chevron. A tap opens its model panel (`open`).
struct AgentRow: View {
    let agent: AgentStepShown
    /// The chat runs on it while the bot's own agent can't answer.
    var inUse = false
    let open: () -> Void
    @Environment(BotStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What the login's name keeps beside the model. It grows with the text: a name cut to a few letters says less than one on a line of its own.
    @ScaledMetric(relativeTo: .footnote) private var leastName: CGFloat = 96

    var body: some View {
        Button(action: open) {
            HStack(spacing: Space.s12) {
                AgentIcon(registry: store.agentRegistry(agent.login.backend), size: 24)
                    .opacity(agent.resting ? 0.4 : 1)
                // One line each where they fit; at larger text sizes, or with a long model name, one under another.
                ViewThatFits(in: .horizontal) {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        HStack(spacing: Space.s8) {
                            name.lineLimit(1)
                            Spacer(minLength: 0)
                            standing.lineLimit(1)
                        }
                        HStack(spacing: Space.s4) {
                            if let account = agent.seat.account {
                                if isNamed(account) {
                                    GivesWay(to: leastName) { Text(verbatim: account).lineLimit(1).truncationMode(.middle) }
                                } else {
                                    Text(verbatim: account).lineLimit(1)
                                }
                                Text(verbatim: "·")
                            }
                            running.lineLimit(1).layoutPriority(1)
                        }
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                    }
                    VStack(alignment: .leading, spacing: Space.s2) {
                        name
                        Group {
                            if let account = agent.seat.account { Text(verbatim: account).lineLimit(isNamed(account) ? 1 : nil).truncationMode(.middle) }
                            running
                        }
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                        standing
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Palette.tertiary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // The computer gives its login's model list, which names its model and tells + which are left.
        .readsModelName(of: ThreadPick(login: agent.login, model: .init(id: nil)), from: store)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: agent)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(agent.summary)
        .accessibilityValue(inUse ? L10n.tr("In use") : agent.restLine ?? "")
        .accessibilityAddTraits(.isButton)
    }

    /// What the app calls a login nobody named is never cut.
    private func isNamed(_ account: String) -> Bool {
        account != L10n.tr("Default login profile") && account != L10n.tr("New login profile")
    }

    private var name: some View { Text(verbatim: agent.seat.agent).foregroundStyle(Palette.text) }

    private var running: Text {
        let running = Text(verbatim: agent.running)
        return agent.fast ? Text("\(running) \(Image(systemName: "bolt"))") : running
    }

    @ViewBuilder private var standing: some View {
        if inUse {
            Text(L10n.tr("In use"))
                .font(.caption.weight(.medium))
                .foregroundStyle(Palette.text)
                .padding(.horizontal, Space.s8)
                .padding(.vertical, Space.s2)
                .background(Palette.bubbleUser, in: Capsule())
        } else if let rest = agent.rest {
            Text(verbatim: rest).font(.caption).foregroundStyle(Palette.tertiary)
        }
    }
}

/// What an `AgentRow` says of the agent it stands for.
struct AgentStepShown: Equatable {
    let login: AgentLogin
    let seat: LoginSeat
    /// The model and its effort ("Opus 5.6 · High"), or a custom agent's command.
    let running: String
    var fast = false
    /// Its login can't answer now, whatever the model.
    var resting = false
    /// Why or until when, in a word or two ("Resets 4:10 PM", "Signed out"), and the whole line for VoiceOver.
    var rest: String?
    var restLine: String?

    /// The row in one line, for VoiceOver: "Claude Code · Work · Opus 5.6 · High".
    var summary: String { ([seat.name, running] + (fast ? [L10n.tr("Fast")] : [])).joined(separator: " · ") }
}

extension BotStore {
    /// `step` as its row shows it, from the lists the computer gave: `bot` is the saved one, for its resting agents.
    func shown(_ step: BotFallback, bot: Bot?, fast: Bool = false, command: String? = nil) -> AgentStepShown {
        let custom = step.backend == "custom"
        let rest = bot?.rest(of: step.login)
        let model = rest ?? bot?.resting.rest(of: step.login, model: step.model)
        let command = custom ? command.flatMap { $0.isEmpty ? nil : $0 } : nil
        return AgentStepShown(login: step.login, seat: custom ? .custom : seat(of: step.login),
                              running: command ?? chipName(ThreadPick(login: step.login, model: .init(id: step.model, options: step.modelOptions))),
                              fast: fast, resting: rest != nil, rest: model?.shortLine, restLine: model.map { L10n.tr($0.line) })
    }
}

extension LoginSeat {
    /// The agent the user names by its command.
    static var custom: LoginSeat { LoginSeat(login: AgentLogin(backend: "custom"), agent: L10n.tr("Custom command")) }
}

/// A line of text that gives way down to `least` before the row it's in counts as too narrow for it.
private struct GivesWay: Layout {
    let least: CGFloat

    init(to least: CGFloat) { self.least = least }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let text = subviews.first else { return .zero }
        let whole = text.sizeThatFits(.unspecified)
        return CGSize(width: min(proposal.width ?? least, whole.width), height: whole.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}
