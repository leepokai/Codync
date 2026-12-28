import CodyncKit
import SwiftUI

/// Bot settings' Project agent settings, under Workspace: the switch for using the default project's agent settings
/// in the chat (saved at once, not with the form), then the project's agent files by agent (each agent folds, kept on
/// this device) and category (each group folded unless it has a problem); past a few files a field filters them,
/// opening whatever matches.
struct ProjectAgentSettings: View {
    let bot: Bot
    let settings: ProjectSettings
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var filter = ""
    /// The user's own fold or unfold, by group id, over the default (open when it has a problem).
    @State private var folds: [String: Bool] = [:]
    /// Agents folded on this device (every bot's), newline-joined agent ids.
    @AppStorage("foldedProjectAgents") private var foldedAgents = ""

    var body: some View {
        let query = settings.activeFilter(filter)
        let groups = settings.groups(filter: query)
        CardSection("Project agent settings") {
            Toggle(isOn: Binding(get: { settings.isOn }, set: { model.setProjectSettings(bot, on: $0) })) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr("Use the project's agent settings in the chat")).foregroundStyle(Palette.text)
                    Text(verbatim: L10n.fill(L10n.tr("From {name}"), ["name": settings.project.folderName]))
                        .font(.caption).foregroundStyle(Palette.secondary).lineLimit(1).truncationMode(.middle)
                    Text(L10n.tr("Live links: edits in the project apply here. Off removes the links; the project's files stay."))
                        .font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .toggleStyle(.codync)
            if settings.isSearchable {
                SearchField("Filter files", text: $filter)
            }
            if groups.isEmpty, !query.isEmpty {
                Text(L10n.tr("No files match")).font(.caption).foregroundStyle(Palette.secondary)
            }
            ForEach(ProjectSettingsGroup.byAgent(groups), id: \.agent) { agent in
                let filtering = !query.isEmpty
                let open = expanded(agent.agent, filtering: filtering)
                AgentHeading(agent: agent.agent, groups: agent.groups, isExpanded: open).transition(.opacity)
                if open.wrappedValue {
                    ForEach(agent.groups) { group in
                        ProjectFileGroup(group: group, isExpanded: expanded(group, filtering: filtering))
                            .transition(.opacity)
                    }
                }
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: settings)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: filter)
    }

    /// Open while filtering; else the user's own choice, or open when it has a problem.
    private func expanded(_ group: ProjectSettingsGroup, filtering: Bool) -> Binding<Bool> {
        Binding(
            get: { filtering || (folds[group.id] ?? group.hasProblem) },
            set: { folds[group.id] = $0 }
        )
    }

    /// Open while filtering (a tap meanwhile changes nothing); else unless folded on this device.
    private func expanded(_ agent: String, filtering: Bool) -> Binding<Bool> {
        Binding(
            get: { filtering || !foldedAgentSet.contains(agent) },
            set: { open in
                guard !filtering else { return }
                var set = foldedAgentSet
                if open { set.remove(agent) } else { set.insert(agent) }
                foldedAgents = set.sorted().joined(separator: "\n")
            }
        )
    }

    private var foldedAgentSet: Set<String> { Set(foldedAgents.split(separator: "\n").map(String.init)) }
}

/// An agent's heading over its groups (its icon and name), which folds them all; folded, it sums up their statuses.
private struct AgentHeading: View {
    let agent: String
    let groups: [ProjectSettingsGroup]
    @Binding var isExpanded: Bool
    @Environment(BotStore.self) private var model

    var body: some View {
        Disclosure(isExpanded: $isExpanded) {
            EmptyView()
        } label: {
            HStack(spacing: Space.s8) {
                AgentIcon(registry: model.agentRegistry(agent), size: 16)
                WordsRow(spacing: Space.s8) {
                    Text(verbatim: model.backendName(agent)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                } beside: {
                    if !isExpanded {
                        Text(verbatim: summary)
                            .font(.caption)
                            .foregroundStyle(groups.contains(where: \.hasProblem) ? Palette.attention : Palette.secondary)
                            .transition(.opacity)
                    }
                }
            }
            .accessibilityAddTraits(.isHeader)
        }
    }

    private var summary: String { summaryText(groups.flatMap(\.files).statusSummary) }
}

/// One agent's files of one category: a foldable heading with the count and a summary of their statuses, then the
/// files when open.
private struct ProjectFileGroup: View {
    let group: ProjectSettingsGroup
    @Binding var isExpanded: Bool

    var body: some View {
        Disclosure(isExpanded: $isExpanded) {
            VStack(alignment: .leading, spacing: Space.s12) {
                ForEach(group.files) { file in
                    ProjectFileRow(file: file).transition(.opacity)
                }
            }
            .padding(.top, Space.s4)
        } label: {
            WordsRow(spacing: Space.s8) {
                HStack(spacing: Space.s6) {
                    Text(L10n.tr(group.category.title)).foregroundStyle(Palette.text)
                    Text(verbatim: "\(group.files.count)").foregroundStyle(Palette.secondary)
                }
            } beside: {
                Text(verbatim: summary)
                    .font(.caption)
                    .foregroundStyle(group.hasProblem ? Palette.attention : Palette.secondary)
            }
        }
    }

    private var summary: String { summaryText(group.summary) }
}

/// A status summary as one line: each phrase with its count, joined by " · ".
private func summaryText(_ counts: [(key: String, count: Int)]) -> String {
    counts.map { L10n.fill(L10n.tr($0.key), ["count": "\($0.count)"]) }.joined(separator: " · ")
}

/// One of the project's agent files: its name and status; `.mcp.json` lists its servers. Long press copies its path.
private struct ProjectFileRow: View {
    let file: ProjectSettingsFile

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s2) {
            Text(verbatim: file.name).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.tail)
            if let status {
                Text(verbatim: status).font(.caption).foregroundStyle(Palette.secondary)
            }
            if file.status == .untrusted {
                Text(L10n.tr("Open the project once with Codex and trust it; Codync then trusts the bot's folder too."))
                    .font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            ForEach(file.servers ?? [], id: \.name) { server in
                Text(verbatim: server.renamed
                     ? "\(server.name) · \(L10n.fill(L10n.tr("runs as {name}"), ["name": server.runsAs]))"
                     : server.name)
                    .font(.caption.monospaced()).foregroundStyle(Palette.secondary)
            }
            if let error = file.error {
                Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .contextActions { [MenuItem("Copy path", icon: "doc.on.doc") { Pasteboard.copy(file.path) }] }
    }

    /// Its status as a phrase; a layered file names where it is linked.
    private var status: String? {
        switch file.status {
        case .linked: L10n.tr("Linked")
        case .layered: [L10n.tr("Under the bot's own"), file.at].compactMap(\.self).joined(separator: " · ")
        case .kept: L10n.tr("Not used: the bot has its own")
        case .untrusted: L10n.tr("Codex doesn't trust this project yet")
        case .failed: L10n.tr("Couldn't link it")
        case .unknown: nil
        }
    }
}
