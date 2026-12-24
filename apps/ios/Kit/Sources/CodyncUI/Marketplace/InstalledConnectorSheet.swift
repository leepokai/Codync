import CodyncKit
import SwiftUI

/// An installed connector's page, opened from Connectors & skills: whether bots can use it (with Reconnect when its
/// sign-in ended or its key was refused), how it was set up, the tools a fresh start lists, its last error, and
/// Remove. Opening it asks the host for `connectorDetails`, which starts the connector, so the tools come in later.
/// The desktop's InstalledConnectorPage.tsx, Android's InstalledConnectorPage.kt and the terminal UI show the same.
/// Its state and the host requests live in `InstalledConnectorPageModel`; this renders it and sends intents.
struct InstalledConnectorSheet: View {
    @State private var page: InstalledConnectorPageModel
    @Environment(\.dismissModal) private var dismiss
    private let signInFlow = ConnectorSignInFlow()
    @State private var editingKeys: InstalledConnector?
    @State private var removing = false

    init(id: String, store: BotStore) {
        _page = State(initialValue: InstalledConnectorPageModel(id: id, store: store))
    }

    private var details: ConnectorDetails? { page.details }
    private var loading: Bool { page.loading }
    private var busy: Bool { page.busy }
    private var installed: InstalledConnector? { page.installed }
    private var name: String { page.name }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title: { Text(name) })
            form
        }
        .background(Palette.background)
        .task { await page.load() }
        .signInCodeDialog(signInFlow.codePrompt)
        .codyncSheet(item: $editingKeys) { c in
            ConnectorCredentialEditor(connector: c) { Task { await page.keySaved() } }
        }
        .confirmation(L10n.fill(L10n.tr("Remove {name}?"), ["name": name]), isPresented: $removing,
                      message: "Bots lose this connector, and the keys saved for it are deleted.") {
            [DialogAction("Remove", destructive: true) { page.remove { dismiss() } }]
        }
    }

    private var form: some View {
        CardForm {
            hero
            connection
            if let details {
                setup(details)
            } else if loading {
                CardSection("Setup") { checking("Checking…") }
            }
            if details != nil || loading { tools }
            if let last = page.lastError { lastError(last) }
            CardSection {
                Button(L10n.tr("Remove"), role: .destructive) { withAnimation(Motion.layout) { removing = true } }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.danger)
                    .disabled(busy)
            }
        }
        .animation(Motion.layout, value: details)
        .animation(Motion.layout, value: loading)
    }

    private var hero: some View {
        VStack(spacing: Space.s8) {
            if let installed { InstalledConnectorLogo(connector: installed, size: 72) }
            if let d = details?.description ?? installed?.description, !d.isEmpty {
                Text(d).foregroundStyle(Palette.secondary).lineLimit(4)
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
    }

    private var connection: some View {
        CardSection("Connection") {
            let lines = page.lines
            HStack(spacing: Space.s12) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr(lines.head)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    if let detail = lines.detail {
                        Text(L10n.tr(detail)).font(.callout).foregroundStyle(Palette.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if busy || (loading && details == nil) { Spinner() }
            }
            if let action = lines.reconnect {
                Button(action == .checkAgain ? L10n.tr("Check again") : L10n.tr("Reconnect")) { reconnect(action) }
                    .buttonStyle(.primary)
                    // A second tap on Check again would start the connector twice.
                    .disabled(busy || (loading && action == .checkAgain))
            }
            if let error = page.actionError {
                Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger).textSelection(.enabled)
            }
        }
    }

    private func setup(_ d: ConnectorDetails) -> some View {
        CardSection("Setup") {
            ValueRow("Installed from") {
                SecondaryLines(main: L10n.tr(d.sourceLabel), detail: d.source == .registry ? d.registryName : nil)
            }
            if let url = d.url {
                ValueRow("Address") { Text(url).lineLimit(2).textSelection(.enabled) }
            } else if let command = d.command {
                ValueRow("Command") { Text(command).lineLimit(2).textSelection(.enabled) }
            }
            ValueRow("Sign-in") {
                SecondaryLines(main: L10n.tr(d.signInLabel),
                               detail: d.signIn == .key && !d.keys.isEmpty ? d.keys.joined(separator: ", ") : d.authLabel.map { L10n.tr($0) })
            }
        }
    }

    private var tools: some View {
        CardSection(details?.toolCount.map { L10n.fill(L10n.tr("Tools ({count})"), ["count": String($0)]) } ?? "Tools") {
            if let details {
                if details.tools.isEmpty {
                    Text(L10n.tr("No tools listed.")).foregroundStyle(Palette.secondary)
                }
                ForEach(details.tools, id: \.name) { tool in
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(tool.name).foregroundStyle(Palette.text).lineLimit(1)
                        if !tool.description.isEmpty {
                            Text(tool.description).font(.caption).foregroundStyle(Palette.secondary).lineLimit(2)
                        }
                    }
                }
            } else {
                checking("Checking tools…")
            }
        }
    }

    private func lastError(_ last: LastError) -> some View {
        CardSection("Last error") {
            ForEach(last.messages, id: \.self) { message in
                Text(L10n.tr(message)).foregroundStyle(Palette.danger).textSelection(.enabled)
            }
            if let at = last.at {
                Text(at.formatted(.relative(presentation: .named))).font(.caption).foregroundStyle(Palette.secondary)
            }
        }
    }

    private func checking(_ phrase: String) -> some View {
        HStack(spacing: Space.s10) {
            Spinner()
            Text(L10n.tr(phrase)).foregroundStyle(Palette.secondary)
        }
    }

    private func reconnect(_ action: ReconnectAction) {
        if page.reconnect(action, signIn: { [signInFlow] in try await signInFlow.signIn($0) }) { editingKeys = installed }
    }
}

/// A value with a quieter line under it, both trailing.
private struct SecondaryLines: View {
    let main: String
    let detail: String?

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.s2) {
            Text(main)
            if let detail {
                Text(detail).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(2)
            }
        }
        .multilineTextAlignment(.trailing)
    }
}

/// An installed connector's logo: a Composio app's own, else the service's.
struct InstalledConnectorLogo: View {
    let connector: InstalledConnector
    let size: CGFloat

    var body: some View {
        if connector.kind == "composio" {
            AppLogo(url: connector.logo, name: connector.name, size: size)
        } else {
            ServiceLogo(website: nil, name: connector.name, registryName: connector.registryName, size: size)
        }
    }
}
