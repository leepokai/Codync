import CodyncKit
import SwiftUI

/// An installed connector's page, opened from Connectors & skills: whether bots can use it (with Reconnect when its
/// sign-in ended or its key was refused), how it was set up, the tools a fresh start lists, its last error, and
/// Remove. Opening it asks the host for `connectorDetails`, which starts the connector, so the tools come in later.
/// The desktop's InstalledConnectorPage.tsx, Android's InstalledConnectorPage.kt and the terminal UI show the same.
struct InstalledConnectorSheet: View {
    let id: String
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    private let signInFlow = ConnectorSignInFlow()
    @State private var details: ConnectorDetails?
    @State private var loading = true
    @State private var busy = false
    @State private var error: String?
    @State private var editingKeys: InstalledConnector?
    @State private var removing = false

    private var installed: InstalledConnector? { model.installedConnectors.first { $0.id == id } }
    private var name: String { details?.name ?? installed?.name ?? "" }
    private var lines: ConnectionLines { ConnectionLines(installed: installed, details: details, loading: loading) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title: { Text(name) })
            form
        }
        .background(Palette.background)
        .task { await load() }
        .signInCodeDialog(signInFlow.codePrompt)
        .codyncSheet(item: $editingKeys) { c in
            ConnectorCredentialEditor(connector: c) { Task { await reload() } }
        }
        .confirmation(L10n.fill(L10n.tr("Remove {name}?"), ["name": name]), isPresented: $removing,
                      message: "Bots lose this connector, and the keys saved for it are deleted.") {
            [DialogAction("Remove", destructive: true) { remove() }]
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
            if let last = LastError(installed: installed, details: details) { lastError(last) }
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
        VStack(spacing: 8) {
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
            let lines = lines
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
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
                    .disabled(busy)
            }
            if let error {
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
                    VStack(alignment: .leading, spacing: 2) {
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
        HStack(spacing: 10) {
            Spinner()
            Text(L10n.tr(phrase)).foregroundStyle(Palette.secondary)
        }
    }

    // MARK: Actions

    private func load() async {
        loading = true
        details = nil
        do {
            let loaded = try await model.connectorDetails(id)
            details = loaded
            error = nil
            // Its check may have just recorded a refused key: the library's row follows.
            if loaded.needsReconnect != (installed?.needsReconnecting ?? false) { await model.refreshPlugins() }
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
        loading = false
    }

    /// After a reconnect: the library's list and this page again.
    private func reload() async {
        await model.refreshPlugins()
        await load()
    }

    private func reconnect(_ action: ReconnectAction) {
        switch action {
        case .signIn:
            run { if try await signInFlow.signIn(id) { await reload() } }
        case .enterKeys:
            editingKeys = installed
        case .checkAgain:
            Task { await reload() }
        }
    }

    private func remove() {
        run {
            try await model.removeConnector(id)
            dismiss()
        }
    }

    private func run(_ work: @escaping @MainActor () async throws -> Void) {
        busy = true
        error = nil
        Task {
            do {
                try await work()
            } catch {
                self.error = error.localizedDescription
            }
            busy = false
        }
    }
}

/// A value with a quieter line under it, both trailing.
private struct SecondaryLines: View {
    let main: String
    let detail: String?

    var body: some View {
        VStack(alignment: .trailing, spacing: 2) {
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
