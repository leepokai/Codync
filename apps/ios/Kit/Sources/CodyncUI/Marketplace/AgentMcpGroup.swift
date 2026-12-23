import CodyncKit
import SwiftUI

/// One group of an agent's MCP servers (`AgentMcpCard`): a small heading, then each server's name and how it stands as
/// text, no dot and no fill. The first few show; "+ N more" opens the rest. A failed one gives its reason when tapped.
struct AgentMcpGroup: View {
    let title: String
    let servers: [AgentMcpServer]
    /// What stands in place of the servers when there are none (nil: nothing, the group is hidden).
    let empty: String?
    @State private var showsAll = false
    @State private var opened: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let shown = 3

    var body: some View {
        if !servers.isEmpty || empty != nil {
            VStack(alignment: .leading, spacing: Space.s8) {
                Text(L10n.tr(title)).font(.caption.weight(.semibold)).foregroundStyle(Palette.secondary)
                if servers.isEmpty, let empty {
                    Text(L10n.tr(empty)).font(.subheadline).foregroundStyle(Palette.tertiary)
                }
                ForEach(showsAll ? servers : Array(servers.prefix(Self.shown))) { row($0) }
                if servers.count > Self.shown {
                    Button {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { showsAll.toggle() }
                    } label: {
                        HStack(spacing: Space.s4) {
                            Text(showsAll ? L10n.tr("Show less") : L10n.fill(L10n.tr("+ {count} more"), ["count": "\(servers.count - Self.shown)"]))
                            Image(systemName: "chevron.right")
                                .font(.system(size: 10, weight: .semibold))
                                .rotationEffect(.degrees(showsAll ? 90 : 0))
                        }
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func row(_ server: AgentMcpServer) -> some View {
        let reason = server.reason.flatMap { $0.isEmpty ? nil : $0 }
        return VStack(alignment: .leading, spacing: Space.s4) {
            HStack(spacing: Space.s8) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(verbatim: server.name).font(.subheadline).foregroundStyle(Palette.text).lineLimit(1)
                    if !server.detail.isEmpty {
                        Text(verbatim: server.detail).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1)
                    }
                }
                Spacer(minLength: Space.s8)
                Text(L10n.tr(server.state.label)).font(.subheadline).foregroundStyle(server.state.ink).lineLimit(1)
            }
            if let reason, opened == server.id {
                Text(verbatim: reason).font(.caption).foregroundStyle(Palette.secondary).textSelection(.enabled)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            guard reason != nil else { return }
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { opened = opened == server.id ? nil : server.id }
        }
    }
}

private extension AgentMcpServer.State {
    var label: String {
        switch self {
        case .connected: "Connected"
        case .needsAuth: "Needs auth"
        case .failed: "Failed"
        case .unchecked: "Not checked"
        case .disabled: "Disabled"
        }
    }

    /// Amber only for what needs the user, red for a failure, quiet ink for the rest.
    var ink: Color {
        switch self {
        case .needsAuth: Palette.attention
        case .failed: Palette.danger
        case .connected, .unchecked, .disabled: Palette.tertiary
        }
    }
}

/// Placeholder rows while the host reads a login's servers.
struct AgentMcpSkeleton: View {
    @State private var dim = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            ForEach(0..<3, id: \.self) { _ in
                HStack {
                    Capsule().frame(width: 130, height: 10)
                    Spacer()
                    Capsule().frame(width: 60, height: 10)
                }
            }
        }
        .foregroundStyle(Palette.field)
        .opacity(dim ? 0.5 : 1)
        .animation(.easeInOut(duration: 0.9).repeatForever(), value: dim)
        .onAppear { dim = true }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.tr("Loading…"))
    }
}
