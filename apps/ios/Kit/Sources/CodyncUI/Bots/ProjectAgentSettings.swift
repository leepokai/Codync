import CodyncKit
import SwiftUI

/// Bot settings' Project agent settings, under Workspace: the switch for using the default project's agent settings
/// in the chat (saved at once, not with the form), then each of the project's agent files and what became of it.
struct ProjectAgentSettings: View {
    let bot: Bot
    let settings: ProjectSettings
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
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
            ForEach(settings.files) { file in
                ProjectFileRow(file: file).transition(.opacity)
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: settings)
    }
}

/// One of the project's agent files: its path, the agent that reads it and its status; `.mcp.json` lists its servers.
private struct ProjectFileRow: View {
    let file: ProjectSettingsFile
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            AgentIcon(registry: model.agentRegistry(file.agent), size: 18)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: file.path).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle)
                Text(verbatim: [model.backendName(file.agent), status].compactMap(\.self).joined(separator: " · "))
                    .font(.caption).foregroundStyle(Palette.secondary)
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
        }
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
