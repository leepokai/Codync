import CodyncKit
import SwiftUI

/// Installing an agent, or Codync's Node.js: the install runs on the computer on its own, so this sheet only watches
/// it. Closing it (Continue in background) leaves it running; opening it again attaches to the same run. The agent,
/// where it installs and how it stands come first; the installer's own output is folded under Details. The desktop
/// (InstallSheet.tsx) and Android (InstallSheet.kt) draw the same; the terminal app shows a row status and a toast.
struct InstallSheet: View {
    /// Nil only for the `node` step, which belongs to the computer.
    let backend: Backend?
    let step: SetupStep
    let back: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.openURL) private var openURL
    @State private var session = TermSession()
    /// A new attempt is a new run on the computer (the one that failed makes way for it).
    @State private var attempt = 0
    @State private var details = false
    /// A few seconds in, it is installing whether or not it printed (npm prints nothing readable until it ends).
    @State private var underway = false
    @State private var copied = false

    private var name: String { step == .node ? "Node.js" : backend?.name ?? L10n.tr("the agent") }
    private var setup: AgentSetup? { session.term.flatMap { term in model.agentSetups.first { $0.term == term } } }
    private var phase: InstallPhase {
        InstallPhase(error: session.error, exitCode: session.exitCode, state: setup?.state, printed: !session.latest.isEmpty || underway)
    }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(L10n.tr(step == .node ? "Add Node.js" : "Install"))
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
            } trailing: {
                EmptyView()
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.s16) {
                    summary
                    status
                    if let command = setup?.command, !command.isEmpty {
                        Text(command)
                            .font(.caption.monospaced())
                            .foregroundStyle(Palette.secondary)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, Space.s10)
                            .padding(.vertical, Space.s8)
                            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
                    }
                    detailsBar
                    // Mounted while folded, so it keeps the whole log and opens on it at once.
                    TerminalSurface(session: session, focusOnOpen: false, background: Palette.bubbleAgent) { openURL($0) }
                        .id(attempt)
                        .padding(Space.s10)
                        .frame(height: details ? 300 : 1)
                        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
                        .clipped()
                        .opacity(details ? 1 : 0)
                        .accessibilityHidden(!details)
                }
                .padding(Space.s16)
            }
            actions
        }
        .background(Palette.background)
        .task(id: attempt) {
            // The run going on, or the one that failed so its log shows; Try again (or no such run) starts one.
            let existing = attempt == 0 ? model.agentSetups.latest(step, for: backend?.id ?? "").flatMap { $0.opensSheet ? $0.term : nil } : nil
            await session.run(model, backend: backend?.id ?? "", step: step, method: nil, attach: existing)
            await model.refreshBackends()
        }
        // A computer before background installs ends an install when its terminal closes: there it is watched to the end.
        .task(id: session.term) {
            underway = false
            guard session.term != nil else { return }
            try? await Task.sleep(for: .seconds(3))
            underway = !Task.isCancelled
        }
        .onDisappear { model.runsSetups ? session.leave() : session.close() }
        // Watching it is seeing how it went: no notice for it in Extensions.
        .onChange(of: [session.term ?? "", model.setupNotices.map(\.term).joined()]) {
            if let term = session.term, model.setupNotices.contains(where: { $0.term == term }) { model.dismissSetupNotice(term) }
        }
        // A question can only be answered in the terminal: show it and give it the keys.
        .onChange(of: phase) { _, new in
            guard new == .needsInput else { return }
            withAnimation(Motion.layout) { details = true }
            session.focus()
        }
    }

    private var summary: some View {
        HStack(spacing: Space.s12) {
            Group {
                if step == .node {
                    Image(systemName: "shippingbox").font(.title3).foregroundStyle(Palette.text)
                } else {
                    AgentIcon(registry: backend?.registry ?? backend?.id, size: 28)
                }
            }
            .frame(width: 48, height: 48)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(48), style: .continuous))
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(name).font(.headline).foregroundStyle(Palette.text).lineLimit(2)
                Text(L10n.fill(L10n.tr("On {name}"), ["name": model.hostName])).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1)
            }
        }
    }

    private var status: some View {
        let texts = phase.texts(code: session.exitCode)
        let detail = session.error.map { L10n.tr($0) } ?? L10n.fill(L10n.tr(texts.detail), ["name": name, "computer": model.hostName, "code": session.exitCode.map(String.init) ?? ""])
        return HStack(alignment: .top, spacing: Space.s12) {
            PhaseMark(phase: phase).frame(width: 22, height: 22)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.tr(texts.title)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                Text(detail).font(.subheadline).foregroundStyle(session.error == nil ? Palette.secondary : Palette.danger).textSelection(.enabled)
                if phase == .installing || phase == .needsInput, !session.latest.isEmpty {
                    Text(session.latest).font(.caption.monospaced()).foregroundStyle(Palette.tertiary).lineLimit(1).padding(.top, Space.s4)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(Space.s16)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private var detailsBar: some View {
        HStack(spacing: Space.s4) {
            Button {
                withAnimation(Motion.layout) { details.toggle() }
                // Keys only go somewhere while it runs.
                if details, phase.isLive { session.focus() }
            } label: {
                HStack(spacing: Space.s4) {
                    Text(L10n.tr("Details")).font(.caption.weight(.medium))
                    Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).rotationEffect(.degrees(details ? 90 : 0))
                }
                .foregroundStyle(Palette.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Spacer(minLength: 0)
            if details {
                IconButton(copied ? "Copied" : "Copy log", systemImage: copied ? "checkmark" : "doc.on.doc", action: copyLog)
                    .transition(.opacity)
            }
        }
    }

    private var actions: some View {
        HStack(spacing: Space.s8) {
            if phase == .failed {
                Button(L10n.tr(copied ? "Copied" : "Copy log"), action: copyLog).buttonStyle(.secondary)
            }
            if phase.isLive {
                Button(L10n.tr("Stop")) {
                    session.stop()
                    back()
                }
                .buttonStyle(.secondary)
            }
            Spacer(minLength: 0)
            switch phase {
            case .done: Button(L10n.tr("Done"), action: back).buttonStyle(.primary)
            case .failed:
                Button(L10n.tr("Try again")) {
                    session = TermSession()
                    attempt += 1
                }
                .buttonStyle(.primary)
            default:
                if model.runsSetups { Button(L10n.tr("Continue in background"), action: back).buttonStyle(.primary) }
            }
        }
        .padding(.horizontal, Space.s16)
        .padding(.vertical, Space.s12)
    }

    private func copyLog() {
        Pasteboard.copy(session.plainLog)
        withAnimation(Motion.fade) { copied = true }
        Task {
            try? await Task.sleep(for: .seconds(2))
            withAnimation(Motion.fade) { copied = false }
        }
    }
}

/// How it stands, at a glance: the orb while it works, a mark once it waits or ended.
private struct PhaseMark: View {
    let phase: InstallPhase

    var body: some View {
        switch phase {
        case .done: Image(systemName: "checkmark.circle.fill").font(.title3).foregroundStyle(Palette.text)
        case .failed: Image(systemName: "exclamationmark.circle.fill").font(.title3).foregroundStyle(Palette.danger)
        case .needsInput: Image(systemName: "exclamationmark.bubble.fill").font(.title3).foregroundStyle(Palette.attention)
        default: ThinkingOrb(size: 20, color: Palette.secondary)
        }
    }
}
