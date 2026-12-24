import CodyncKit
import SwiftUI

/// The bot's chat starts over: what the new conversation carries, which the user can edit, or turn down to carry on.
struct HandoffCardRow: View {
    let entry: Entry
    let card: HandoffCard
    @Environment(BotStore.self) private var model
    @State private var expanded = false
    @State private var editing = false

    var body: some View {
        if card.isDraft {
            VStack(alignment: .leading, spacing: Space.s10) {
                Label(L10n.tr(entry.data.text ?? ""), systemImage: "arrow.triangle.branch")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                Disclosure(isExpanded: $expanded) {
                    carried
                } label: {
                    Text(L10n.tr("What it carries")).font(.footnote.weight(.medium)).foregroundStyle(Palette.text)
                }
                HStack(spacing: Space.s8) {
                    if model.answering[entry.id] != nil {
                        Spinner()
                    } else {
                        Button(L10n.tr("Keep this conversation")) { model.keepConversation(entry) }
                            .buttonStyle(SecondaryButtonStyle())
                        IconButton("Edit what it carries", systemImage: "pencil") {
                            withAnimation(Motion.layout) { editing = true }
                        }
                    }
                }
            }
            .padding(Space.s12)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.l))
            .padding(.trailing, Space.s40)
            .codyncSheet(isPresented: $editing) { HandoffEditorView(entry: entry, text: card.text ?? "") }
        } else {
            Disclosure(isExpanded: $expanded) {
                carried
            } label: {
                Label(L10n.tr(entry.data.text ?? ""), systemImage: "arrow.triangle.branch")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
            }
        }
    }

    private var carried: some View {
        Text(card.text ?? "")
            .font(.footnote.monospaced())
            .foregroundStyle(Palette.secondary)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The bot moved to another agent of its chain, or back to its own: one line, like a fresh conversation's, that
/// unfolds to what the new agent was told.
struct AgentSwitchRow: View {
    let entry: Entry
    let change: AgentSwitch
    @State private var expanded = false

    var body: some View {
        if change.manual == true || change.switchNote != nil {
            SwitchDivider(change: change)
        } else if let carried = change.carried, !carried.isEmpty {
            Disclosure(isExpanded: $expanded) {
                CarriedText(text: carried)
            } label: {
                line
            }
        } else {
            line.frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var line: some View {
        Label(L10n.tr(entry.data.text ?? ""), systemImage: "arrow.turn.down.right")
            .font(.footnote)
            .foregroundStyle(Palette.secondary)
    }
}

/// Every agent of the chain was out of usage: the message goes out again when a limit resets, with Cancel until then.
struct ResendRow: View {
    let entry: Entry
    let resend: Resend
    let line: String
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: Space.s10) {
            Label(line, systemImage: "clock.arrow.circlepath")
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
            Spacer(minLength: Space.s8)
            if resend.state == .pending {
                Button(L10n.tr("Cancel")) { model.cancelResend(entry.botId) }
                    .buttonStyle(.secondary)
                    .disabled(model.isOffline)
                    .transition(.opacity)
            }
        }
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: resend.state)
        .accessibilityIdentifier("resend-notice")
    }
}

/// Both manual and automatic moves unfold to what the new agent was told.
private struct SwitchDivider: View {
    let change: AgentSwitch
    @Environment(BotStore.self) private var model
    @State private var expanded = false

    @State private var reported = false

    var body: some View {
        VStack(spacing: Space.s8) {
            HStack(spacing: Space.s10) {
                rule
                if let carried = change.carried, !carried.isEmpty {
                    Button { withAnimation(Motion.layout) { expanded.toggle() } } label: { line }
                        .buttonStyle(.plain)
                        .layoutPriority(1)
                } else {
                    line
                }
                rule
            }
            .onPreferenceChange(Text.LayoutKey.self) { layouts in
                if !reported, layouts.contains(where: { $0.layout.isTruncated }) {
                    reported = true
                    Analytics.shared.capture(.switchNoticeTruncated)
                }
            }
            if expanded, let carried = change.carried {
                CarriedText(text: carried)
            }
        }
    }

    private var state: String? {
        if change.state != nil, change.resumed == true { return "Same session" }
        return switch change.state {
        case .pending: "Context handoff pending"
        case .handedOff: "Context handed off"
        case .switched: "Switched"
        case nil: nil
        }
    }

    private var line: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.s6) { heading; source; target; note }
            VStack(spacing: Space.s4) {
                heading
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Space.s6) { source; target }
                    VStack(spacing: Space.s4) { source; target }
                }
                note
            }
        }
        .font(.caption)
        .foregroundStyle(Palette.secondary)
        .lineLimit(nil)
        .fixedSize(horizontal: false, vertical: true)
        .layoutPriority(1)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var heading: some View {
        if change.manual == true {
            HStack(spacing: Space.s6) {
                Image(systemName: "arrow.left.arrow.right").accessibilityHidden(true)
                if let state { Text(L10n.tr(state)) }
                disclosure
            }
        }
    }

    private var source: some View { side(change.from, change.fromName) }

    private var target: some View {
        HStack(spacing: Space.s6) {
            Image(systemName: "arrow.right").imageScale(.small).accessibilityLabel("→")
            side(change.to, change.toName)
        }
    }

    @ViewBuilder private var note: some View {
        if let text = change.switchNote {
            HStack(spacing: Space.s4) {
                Text("(\(text))").multilineTextAlignment(.center)
                disclosure
            }
        }
    }

    @ViewBuilder private var disclosure: some View {
        if change.carried?.isEmpty == false {
            Image(systemName: expanded ? "chevron.down" : "chevron.right").imageScale(.small).accessibilityHidden(true)
        }
    }

    private func side(_ backend: String?, _ name: String?) -> some View {
        HStack(spacing: Space.s4) {
            AgentIcon(registry: backend.map(model.agentRegistry), size: 12).accessibilityHidden(true)
            Text(name ?? "").foregroundStyle(Palette.text)
        }
    }

    private var rule: some View {
        Rectangle().fill(Palette.border).frame(height: 1).frame(maxWidth: .infinity)
    }
}

/// What an agent taking over was told, unfolded under its line.
private struct CarriedText: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(Palette.secondary)
            .textSelection(.enabled)
            .padding(Space.s12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.m))
            .transition(.opacity)
    }
}

/// Edits what the next conversation starts with.
struct HandoffEditorView: View {
    let entry: Entry
    @State private var text: String
    @State private var saving = false
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss

    init(entry: Entry, text: String) {
        self.entry = entry
        _text = State(initialValue: text)
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Edit the handoff") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") {
                        saving = true
                        Task {
                            if await model.editHandoff(entry, text: trimmed) { dismiss() }
                            saving = false
                        }
                    }
                    .disabled(trimmed.isEmpty)
                }
            }
            CardForm {
                CardSection(footer: "Your next message starts a fresh conversation that begins with this.") {
                    TextField(L10n.tr("What the new conversation should know"), text: $text, axis: .vertical)
                        .lineLimit(10...24)
                        .font(.footnote.monospaced())
                }
            }
            .textFieldStyle(.plain)
        }
        .background(Palette.background)
    }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
}
