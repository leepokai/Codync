import CodyncKit
import SwiftUI

/// Skills, connectors, rules and plugins the agent already has in the user's home, which every login of it brings: under
/// the agent's login profiles, or on its sheet for an agent without them. An agent whose MCP servers the host lists per
/// login (`AgentMcpCard`) gets that card in place of the Connectors row.
struct AgentBrings: View {
    let backend: Backend
    var title = "What the agent brings"
    /// The login the MCP card opens on (a bot's own); nil: the default login.
    var loginProfile: String?
    /// True on Login profiles, where a supported agent shows `AgentMcpCard` in place of the Connectors row.
    var showsMcp = false
    @Environment(BotStore.self) private var model
    @State private var gear: AgentGear?
    @State private var failed = false
    @State private var skills = false
    @State private var connectors = false
    @State private var rules = false
    @State private var plugins = false

    private static let icon: CGFloat = 26

    var body: some View {
        // A stack, not a Group: `.task` on a Group with nothing in it never runs, so nothing would load.
        VStack(alignment: .leading, spacing: Space.s12) {
            if failed {
                CardSection {
                    Text(L10n.tr("Couldn't load what this agent brings."))
                        .font(.footnote)
                        .foregroundStyle(Palette.danger)
                }
            } else if let gear, gear.shows(connectors: listsConnectors) {
                CardSection(title) {
                    VStack(alignment: .leading, spacing: Space.s14) {
                        row("Skills", gear.skills, $skills)
                        if listsConnectors { row("Connectors", gear.connectors, $connectors) }
                        row("Rules", gear.rules, $rules)
                        row("Plugins", gear.plugins, $plugins)
                    }
                }
            }
            if hasMcp {
                AgentMcpCard(backend: backend, initialLoginProfile: loginProfile)
            }
        }
        // Loaded again when the computer comes back online, so a failed load doesn't stay.
        .task(id: [backend.id, model.connection == .online ? "online" : "waiting"]) { await load() }
    }

    @ViewBuilder private func row(_ title: String, _ items: [AgentGearItem], _ open: Binding<Bool>) -> some View {
        if !items.isEmpty {
            Disclosure(isExpanded: open) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(item.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                            let note = item.description.isEmpty ? item.detail : item.description
                            if !note.isEmpty {
                                Text(note).font(.caption).foregroundStyle(Palette.secondary).lineLimit(2)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, Space.s8)
                        .padding(.leading, Self.icon + Space.s10)
                        .overlay(alignment: .top) {
                            if index > 0 {
                                Rectangle().fill(Palette.border).frame(height: 0.5).padding(.leading, Self.icon + Space.s10)
                            }
                        }
                    }
                }
            } label: {
                HStack(spacing: Space.s10) {
                    Image(systemName: icon(title))
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .frame(width: Self.icon, height: Self.icon)
                        .background(Palette.bubbleAgent, in: Circle())
                    Text(L10n.tr(title))
                    Spacer(minLength: Space.s8)
                    Text("\(items.count)")
                        .font(.caption.weight(.semibold))
                        .monospacedDigit()
                        .foregroundStyle(Palette.secondary)
                        .padding(.horizontal, Space.s6)
                        .padding(.vertical, Space.s2)
                        .background(Palette.bubbleAgent, in: Capsule())
                }
                .layoutPriority(1)
            }
        }
    }

    private var hasMcp: Bool { showsMcp && backend.supportsAgentMcp }

    /// The Connectors row stays unless the host lists the agent's MCP servers per login here.
    private var listsConnectors: Bool { !hasMcp }

    private func icon(_ title: String) -> String {
        switch title {
        case "Skills": "book.pages"
        case "Connectors": "point.3.connected.trianglepath.dotted"
        case "Rules": "list.bullet.rectangle"
        default: "square.grid.2x2"
        }
    }

    private func load() async {
        guard model.connection == .online else { return }
        failed = false
        gear = nil
        do {
            gear = try await model.agentBrings(backend.id)
        } catch is CancellationError {
        } catch {
            failed = true
        }
    }
}

extension AgentGear {
    fileprivate func shows(connectors listed: Bool) -> Bool { !skills.isEmpty || (listed && !connectors.isEmpty) || !rules.isEmpty || !plugins.isEmpty }
}
