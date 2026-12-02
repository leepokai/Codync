import CodyncKit
import SwiftUI

/// Bot settings' Project agent settings, under Workspace: the switch for using the default project's agent settings
/// in the chat (saved at once, not with the form), then the project's agent files by agent and category, each group
/// folded unless it has a problem; past a few files a field filters them.
struct ProjectAgentSettings: View {
    let bot: Bot
    let settings: ProjectSettings
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var filter = ""
    /// The user's own fold or unfold, by group id, over the default (open when it has a problem).
    @State private var folds: [String: Bool] = [:]

    var body: some View {
        let query = settings.activeFilter(filter)
        let groups = settings.groups(filter: query)
        CardSection("Project agent settings") {
            Toggle(isOn: Binding(get: { settings.isOn }, set: { model.setProjectSettings(bot, on: $0) })) {
                VStack(alignment: .leading, spacing: 3) {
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
                AgentHeading(agent: agent.agent).transition(.opacity)
                ForEach(agent.groups) { group in
                    ProjectFileGroup(group: group, isExpanded: expanded(group, filtering: !query.isEmpty))
                        .transition(.opacity)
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
}

/// An agent's heading over its groups: its icon and name.
private struct AgentHeading: View {
    let agent: String
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(spacing: 8) {
            AgentIcon(registry: model.agentRegistry(agent), size: 16)
            Text(verbatim: model.backendName(agent)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// One agent's files of one category: a foldable heading with the count and a summary of their statuses, then the
/// files when open.
private struct ProjectFileGroup: View {
    let group: ProjectSettingsGroup
    @Binding var isExpanded: Bool

    var body: some View {
        Disclosure(isExpanded: $isExpanded) {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(group.files) { file in
                    ProjectFileRow(file: file).transition(.opacity)
                }
            }
            .padding(.top, 4)
        } label: {
            HStack(spacing: 6) {
                Text(L10n.tr(group.category.title)).foregroundStyle(Palette.text)
                Text(verbatim: "\(group.files.count)").foregroundStyle(Palette.secondary)
                Spacer(minLength: 8)
                Text(verbatim: summary)
                    .font(.caption).lineLimit(1)
                    .foregroundStyle(group.hasProblem ? Palette.attention : Palette.secondary)
            }
        }
    }

    private var summary: String {
        group.summary.map { L10n.fill(L10n.tr($0.key), ["count": "\($0.count)"]) }.joined(separator: " · ")
    }
}

/// One of the project's agent files: its name and status; `.mcp.json` lists its servers. Long press copies its path.
private struct ProjectFileRow: View {
    let file: ProjectSettingsFile

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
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
                Text(verbatim: error).font(.caption).foregroundStyle(Palette.danger)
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
