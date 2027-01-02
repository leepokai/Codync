import CodyncKit
import SwiftUI

/// Credentials go through the setup API; only the request's state is a chat entry.
struct ConnectionRequestCard: View {
    let entry: Entry
    let request: ConnectionRequest
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private let signInFlow = ConnectorSignInFlow()
    @State private var app: ComposioApp?
    @State private var item: MarketConnector?
    @State private var agent: Backend?
    @State private var value = ""
    @State private var username = ""
    @State private var busy = false
    /// Its sign-in waits for the browser: Connect opens the page again, for whoever came back without finishing.
    @State private var signingIn = false
    @State private var running: Task<Void, Never>?
    @State private var error: String?

    private var pending: Bool { request.status == "pending" }
    private var folderTrust: Bool { request.kind == "folderTrust" }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            HStack(spacing: Space.s14) {
                logo
                WordsRow {
                    Text(request.title).font(.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    if let text = entry.data.text {
                        // An agent's sign-in and a folder's trust are the computer's own cards; on another the bot says
                        // why it asks. A folder trust card's text explains the risk, so it is shown whole.
                        Text(folderTrust || request.kind == "agent" ? L10n.tr(text) : text).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(folderTrust ? nil : 2)
                    }
                } beside: {
                    trailing
                }
            }
            WorkThreadLine(data: entry.data)
            // The card has no fill, so each field gets one.
            if pending, folderTrust {
                FolderTrustActions(entry: entry)
            } else if pending, request.kind == "login" {
                TextField(L10n.tr("Username or email"), text: $username)
                    .plainTextInput()
                    .pill(fill: Palette.bubbleAgent)
                SecureField(L10n.tr("Password or op:// reference"), text: $value)
                    .plainTextInput()
                    .pill(fill: Palette.bubbleAgent)
                Text(L10n.tr("Saved securely on this computer. The bot types it into the sign-in page but never sees it."))
                    .font(.caption).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
            } else if pending, request.kind == "secret" {
                Text("\(request.field ?? L10n.tr("Credential")) · \(request.location ?? "")")
                    .font(.caption).foregroundStyle(Palette.secondary)
                SecureField(L10n.tr("Credential or op:// reference"), text: $value)
                    .plainTextInput()
                    .pill(fill: Palette.bubbleAgent)
                Text(L10n.tr("Saved securely on this computer. Never added to the conversation."))
                    .font(.caption).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if let error { Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger) }
        }
        .padding(.horizontal, Space.s16)
        .padding(.vertical, Space.s14)
        .overlay(RoundedRectangle(cornerRadius: Radius.xl, style: .continuous).strokeBorder(Palette.border))
        // A card, not a banner: full width on a phone, capped on wider screens.
        .frame(maxWidth: 400, alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: request.status)
        .textFieldStyle(.plain)
        .codyncSheet(item: $item) { item in
            ConnectorDetailSheet(item: item, from: .chat, requestId: entry.id) { self.item = nil }
        }
        .codyncSheet(item: $app) { app in
            ComposioConnectSheet(app: app, requestId: entry.id) { self.app = nil }
        }
        .codyncSheet(item: $agent) { AgentSheet(initial: $0, recheck: request.loginProfile == nil, signInLoginProfile: request.loginProfile) }
        .signInCodeDialog(signInFlow.codePrompt)
        .onDisappear { value = ""; username = "" }
    }

    /// The agent, website or service the request is for.
    @ViewBuilder private var logo: some View {
        switch request.kind {
        case "agent", "folderTrust":
            let backend = model.hello?.backends.first { $0.id == request.backend }
            AgentIcon(registry: backend?.registry ?? request.backend, size: 26)
                .frame(width: 46, height: 46)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(46), style: .continuous))
        case "app":
            AppLogo(url: request.logo, name: request.title)
        case "login":
            // A login's site is a domain, or an app's name (no logo to find for that).
            ServiceLogo(website: nil, site: request.site.flatMap { $0.contains(".") ? $0 : nil }, name: request.title)
        default:
            ServiceLogo(website: nil, name: request.title, registryName: request.registryName)
        }
    }

    @ViewBuilder private var trailing: some View {
        if pending, folderTrust {
            // Its Trust / Not now sit under the text (FolderTrustActions).
            EmptyView()
        } else if pending {
            HStack(spacing: Space.s6) {
                if busy { Spinner() }
                Button(L10n.tr(connectTitle)) { connect() }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled((busy && !signingIn) || (["secret", "login"].contains(request.kind) && value.isEmpty))
            }
        } else {
            HStack(spacing: Space.s6) {
                if request.status == "ready" { Image(systemName: "checkmark").fontWeight(.semibold) }
                Text(L10n.tr(doneStatus))
            }
            .font(.subheadline)
            .foregroundStyle(Palette.secondary)
        }
    }

    private var connectTitle: String {
        switch request.kind {
        case "agent": "Sign in"
        case "login": "Save"
        default: "Connect"
        }
    }

    private var doneTitle: String {
        switch request.kind {
        case "agent": "Signed in"
        case "login": "Saved"
        case "folderTrust": "Trusted"
        default: "Connected"
        }
    }

    /// What a card no longer pending says it ended as.
    private var doneStatus: String {
        switch request.status {
        case "ready": doneTitle
        case "expired": "Expired"
        case "declined" where folderTrust: "Not trusted"
        default: "Cancelled"
        }
    }

    private func connect() {
        guard let client = model.client else { return }
        let earlier = running
        running = Task {
            earlier?.cancel()
            await earlier?.value
            busy = true
            error = nil
            defer { busy = false; signingIn = false }
            do {
                if request.kind == "agent" {
                    // The host completes the card and resends the messages once the sheet finds it signed in.
                    if let backend = model.hello?.backends.first(where: { $0.id == request.backend }) {
                        withAnimation(Motion.layout) { agent = backend }
                    } else {
                        error = "Open \(request.title) in Extensions to sign in."
                    }
                } else if request.kind == "app", let toolkit = request.toolkit {
                    withAnimation(Motion.layout) { app = ComposioApp(slug: toolkit, name: request.title) }
                } else if request.kind == "login" {
                    try await client.finishConnectionRequest(entry.id, value: value, username: username)
                    value = ""
                } else if request.kind == "secret" {
                    try await client.finishConnectionRequest(entry.id, value: value)
                    value = ""
                } else if let id = request.connectorId {
                    let connectors = try await client.connectors()
                    signingIn = connectors.first { $0.id == id }?.connectSignsIn == true
                    // Cancelled: the card stays pending.
                    if signingIn, try await !signInFlow.signIn(id) { return }
                    signingIn = false
                    try await client.finishConnectionRequest(entry.id, connectorId: id)
                } else if let name = request.registryName {
                    let loaded = try await client.connectorInfo(name)
                    withAnimation(Motion.layout) { item = loaded }
                }
            } catch {
                // Cancelled: the next Connect took its place.
                if !Task.isCancelled { self.error = error.localizedDescription }
            }
        }
    }
}

struct CredentialsView: View {
    @Environment(BotStore.self) private var model
    @State private var selected: InstalledConnector?
    @State private var token = ""
    @State private var status: CredentialStatus?
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Credentials") {}
            CardForm {
                CardSection("Storage") {
                    Text(L10n.tr(status?.provider ?? "System credential store"))
                    Text(L10n.tr("Encrypted on the connected computer."))
                        .foregroundStyle(Palette.secondary)
                }
                CardSection("Saved connections") {
                    ForEach(model.installedConnectors.filter { !$0.keys.isEmpty }) { connector in
                        Button { withAnimation(Motion.layout) { selected = connector } } label: {
                            HStack { Text(connector.name); Spacer(); Image(systemName: "chevron.right") }
                        }
                        .buttonStyle(.plain)
                    }
                    if !model.installedConnectors.contains(where: { !$0.keys.isEmpty }) {
                        Text(L10n.tr("No saved connection credentials yet."))
                            .font(.caption).foregroundStyle(Palette.secondary)
                    }
                    Text(L10n.tr("Values stay hidden. Select a connection to replace its credentials."))
                        .font(.caption).foregroundStyle(Palette.secondary)
                }
                LoginsSection()
                CardSection("1Password", footer: "Use a service account with read access only to a dedicated shared vault. The 1Password CLI must be installed on the computer.") {
                    Text(L10n.tr(status?.onePasswordConnected == true ? "Connected" : "Connect a shared vault"))
                    CredentialFieldRow("Service account token") {
                        SecureField(L10n.tr("Paste your token"), text: $token).plainTextInput()
                    }
                    Button(L10n.tr("Connect")) { save(token) }.buttonStyle(PrimaryButtonStyle()).disabled(busy || token.isEmpty)
                    if status?.onePasswordConnected == true {
                        Button(L10n.tr("Disconnect")) { save("") }.buttonStyle(SecondaryButtonStyle()).disabled(busy)
                    }
                    Text(L10n.tr("Use op://vault/item/field in a connector's credential field. Codync retrieves the value when the connector runs."))
                        .font(.footnote).foregroundStyle(Palette.secondary)
                }
                if busy { Spinner() }
                if let error { Text(L10n.tr(error)).foregroundStyle(Palette.danger) }
            }
        }
        .background(Palette.background)
        .textFieldStyle(.plain)
        .codyncSheet(item: $selected) { ConnectorCredentialEditor(connector: $0) }
        .task {
            await model.refreshPlugins()
            do { status = try await model.client?.credentialStatus() }
            catch { self.error = error.localizedDescription }
        }
        .onDisappear { token = "" }
    }

    private func save(_ value: String) {
        guard let client = model.client else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do { status = try await client.setOnePasswordToken(value); token = "" }
            catch { self.error = error.localizedDescription }
        }
    }
}

/// Website and app logins bots type through the computer tool; passwords stay hidden.
private struct LoginsSection: View {
    @Environment(BotStore.self) private var model
    @State private var logins: [SavedLogin] = []
    @State private var site = ""
    @State private var username = ""
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        CardSection("Sign-ins", footer: "Bots type these into the matching website or app and never see the password. You can use an op:// reference.") {
            ForEach(logins) { login in
                HStack {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(login.site)
                        if !login.username.isEmpty { Text(login.username).font(.caption).foregroundStyle(Palette.secondary) }
                    }
                    Spacer()
                    IconButton("Remove", systemImage: "trash") { remove(login) }
                }
            }
            CredentialFieldRow("Website or app") {
                TextField("github.com", text: $site).plainTextInput()
            }
            CredentialFieldRow("Username or email") {
                TextField("name@example.com", text: $username).plainTextInput()
            }
            CredentialFieldRow("Password") {
                SecureField(L10n.tr("Password or op:// reference"), text: $password).plainTextInput()
            }
            Button(L10n.tr("Save sign-in")) { save() }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(busy || site.isEmpty || password.isEmpty)
            if let error { Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger) }
        }
        .task { await load() }
        .onDisappear { password = "" }
    }

    private func load() async {
        do { logins = try await model.client?.logins() ?? [] } catch { self.error = error.localizedDescription }
    }

    private func save() {
        guard let client = model.client else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await client.saveLogin(site: site, username: username, password: password)
                site = ""; username = ""; password = ""
                await load()
            } catch { self.error = error.localizedDescription }
        }
    }

    private func remove(_ login: SavedLogin) {
        guard let client = model.client else { return }
        Task {
            do {
                try await client.removeLogin(login.id)
                withAnimation(Motion.layout) { logins.removeAll { $0.id == login.id } }
            } catch { self.error = error.localizedDescription }
        }
    }
}

private struct CredentialFieldRow<Content: View>: View {
    let title: String
    let content: Content

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            Text(L10n.tr(title)).font(.caption).foregroundStyle(Palette.secondary)
            content.accessibilityLabel(L10n.tr(title))
        }
    }
}
