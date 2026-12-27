import CodyncKit
import SwiftUI

/// Above the agents: an install that ended or asks something while its sheet was closed, until the user opens it or
/// puts it away. Failing and asking bring the user back; a finished one just says so. A failed one carries the coral
/// notification dot. As the desktop's SetupNotices.
struct SetupNotices: View {
    /// Opens the install: an agent's sheet on its progress, or Node.js's sheet (nil).
    let open: (Backend?) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        ForEach(model.setupNotices, id: \.term) { notice in
            if let row = row(notice) { row }
        }
    }

    private func row(_ notice: AgentSetup) -> SetupNoticeRow? {
        let backend = model.hello?.backends.first { $0.id == notice.backend }
        if notice.step == .install, backend == nil { return nil }
        return SetupNoticeRow(notice: notice, backend: notice.step == .node ? nil : backend, computer: model.hostName) {
            model.dismissSetupNotice(notice.term)
            open(backend)
        } dismiss: {
            model.dismissSetupNotice(notice.term)
        }
    }
}

private struct SetupNoticeRow: View {
    let notice: AgentSetup
    let backend: Backend?
    let computer: String
    let open: () -> Void
    let dismiss: () -> Void

    private var title: String {
        switch notice.state {
        case .done: "{name} is installed"
        case .failed: "Couldn't install {name}"
        default: "{name} needs your input"
        }
    }

    private var detail: String {
        switch notice.state {
        case .done: "Ready on {computer}."
        case .failed: "Open it to see the log and try again."
        default: "The installer on {computer} is asking something."
        }
    }

    var body: some View {
        HStack(spacing: Space.s12) {
            Group {
                if let backend {
                    AgentIcon(registry: backend.registry ?? backend.id, size: 18)
                } else {
                    Image(systemName: "shippingbox").fixedTextSize().foregroundStyle(Palette.secondary)
                }
            }
            .frame(width: 32, height: 32)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(32), style: .continuous))
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.fill(L10n.tr(title), ["name": backend?.name ?? "Node.js"])).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                Text(L10n.fill(L10n.tr(detail), ["computer": computer])).font(.caption).foregroundStyle(Palette.secondary)
            }
            Spacer(minLength: 0)
            // A failed install is news until it's opened or put away: the coral dot, as on the desktop.
            if notice.state == .failed { NotificationDotView(.failed) }
            if notice.state != .done {
                Button(L10n.tr(notice.state == .failed ? "Details" : "Answer"), action: open)
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(notice.state == .failed ? Palette.text : Palette.onAccent)
                    .padding(.horizontal, Space.s14)
                    .padding(.vertical, Space.s8)
                    .background(notice.state == .failed ? Palette.bubbleAgent : Palette.accentFill, in: Capsule())
            }
            IconButton("Dismiss", systemImage: "xmark", action: dismiss)
        }
        .padding(.leading, Space.s12)
        .padding(.trailing, Space.s6)
        .padding(.vertical, Space.s10)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .transition(.opacity)
        .accessibilityElement(children: .contain)
    }
}
