import CodyncKit
import SwiftUI

/// One agent's login profiles, apart from its setup (desktop `AgentLogins`): the default login with its state, the
/// others with their sign-in and keys, and what every login brings. Marketplace's Login profiles section lists one per
/// agent; an agent's sheet opens it as a page. The agent's own setup (install, the default sign-in) stays in its
/// sheet, which `openSetup` opens.
struct AgentLogins: View {
    let backend: Backend
    let openSetup: () -> Void
    /// The login the MCP card opens on (a bot's own); nil: the default login.
    var loginProfile: String?
    @Environment(BotStore.self) private var model
    @State private var step: LoginProfileStep?
    @State private var checking = false
    @State private var error: String?

    private var status: String {
        if checking { return "Checking…" }
        switch backend.signedIn {
        case true?: return "Signed in."
        case false?: return "Not signed in yet."
        case nil: return "Couldn't tell. Skip this if you've already signed in on \(model.hostName)."
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            LoginProfiles(backend: backend, title: backend.name, footer: nil, status: status, checking: checking,
                          check: { Task { await check() } }, signIn: { step = .signIn($0) }, editKeys: { step = .keys($0) }) {
                // The default login signs in where the agent is set up.
                if backend.signedIn != true, !checking {
                    SetupOptionRow(title: "Sign in", detail: "Opens the agent’s setup.", icon: "person.crop.circle", action: openSetup)
                }
                if let error {
                    Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled)
                }
            }
            // Read from the user's home: an account login profile's folder shares that setup, and an API key one runs
            // on the home itself, so every login brings the same.
            AgentBrings(backend: backend, title: "Brought in by default", loginProfile: loginProfile, showsMcp: true)
        }
        .codyncSheet(item: $step) { shown in
            switch shown {
            case .signIn(let id):
                SetupTerminalView(backend: backend, loginProfile: id) { step = nil }
            case .keys(let id):
                if let profile = backend.loginProfiles?.first(where: { $0.id == id }) {
                    LoginProfileKeysForm(backend: backend, profile: profile) { step = nil }
                }
            }
        }
        // A sign-in terminal closed, by Back or a swipe: ask the agent whether it went through, and as whom.
        .onChange(of: step) { old, new in
            guard new == nil, case .signIn(let id)? = old else { return }
            Task {
                do { try await model.checkLoginProfile(backend.id, loginProfile: id); error = nil } catch { self.error = error.localizedDescription }
            }
        }
    }

    private func check() async {
        guard let client = model.client, !checking else { return }
        checking = true
        defer { checking = false }
        do {
            _ = try await client.agentAuth(backend.id)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        await model.refreshBackends()
    }
}

/// What a login profile's sheet shows: its sign-in terminal (an account) or its key form (an API key).
private enum LoginProfileStep: Identifiable, Hashable {
    case signIn(String)
    case keys(String)
    var id: Self { self }
}
