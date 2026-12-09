import CodyncKit
import SwiftUI

/// The MCP servers an agent reaches under one of its logins (`agentMcp`), read only: the login's own account
/// connectors, then the setup every login shares. Shows for an agent the host answers `supported` for, and nothing
/// for the others. Picking another login reloads this card alone; what was read shows again at once.
struct AgentMcpCard: View {
    let backend: Backend
    @Environment(BotStore.self) private var model
    /// The login shown ("" is the default login): the bot's own when opened from one.
    @State private var picked: String
    @State private var failed = false
    @State private var refreshing = false
    /// The first answer is taking a while, so a skeleton stands in for it (an agent without MCP answers at once).
    @State private var slow = false

    init(backend: Backend, initialLoginProfile: String? = nil) {
        self.backend = backend
        _picked = State(initialValue: initialLoginProfile ?? "")
    }

    /// `picked`, unless that login profile was removed.
    private var login: String { backend.loginProfiles?.contains { $0.id == picked } == true ? picked : "" }
    private var cached: AgentMcp? { model.agentMcpCache[AgentMcpKey(backend: backend.id, loginProfile: login)] }
    private var supported: Bool? { model.agentMcpSupported(backend.id) }
    private var profile: LoginProfile? { backend.loginProfiles?.first { $0.id == login } }
    /// An account login that isn't signed in has no account connectors to read.
    private var signedIn: Bool { profile.map(\.signedIn) ?? (backend.signedIn != false) }

    var body: some View {
        // A stack, not a Group: `.task` on a Group with nothing in it never runs, so nothing would load.
        VStack(alignment: .leading, spacing: 0) {
            if supported == true || (supported == nil && slow) {
                CardSection("MCP servers") {
                    VStack(alignment: .leading, spacing: 14) { content }
                } accessory: { picker }
            }
        }
        .animation(Motion.fade, value: cached)
        // Loaded again when the computer comes back online, so a failed load doesn't stay.
        .task(id: [backend.id, login, model.connection == .online ? "online" : "waiting"]) { await reload(refresh: false) }
        .task {
            try? await Task.sleep(for: .milliseconds(400))
            slow = true
        }
    }

    @ViewBuilder private var content: some View {
        if failed {
            HStack(spacing: 8) {
                Text(L10n.tr("Couldn't load this login's connectors.")).font(.footnote).foregroundStyle(Palette.danger)
                Spacer(minLength: 8)
                refreshButton
            }
        } else if let cached {
            AgentMcpGroup(title: backend.id == "codex" ? "This login's account · ChatGPT apps" : "This login's account",
                          servers: signedIn ? cached.servers(in: .account) : [],
                          empty: signedIn ? "No account connectors on this login" : "Sign in to see this login's connectors")
            AgentMcpGroup(title: "From shared setup", servers: cached.servers(in: .shared), empty: nil)
            footer(cached)
        } else {
            AgentMcpSkeleton()
        }
    }

    private func footer(_ answer: AgentMcp) -> some View {
        HStack(spacing: 6) {
            if answer.checkedAt > 0 {
                let ago = Date(milliseconds: answer.checkedAt).formatted(.relative(presentation: .numeric, unitsStyle: .abbreviated))
                Text(L10n.fill(L10n.tr("Checked {time}"), ["time": ago]) + " ·")
            }
            refreshButton
        }
        .font(.caption)
        .foregroundStyle(Palette.tertiary)
    }

    private var refreshButton: some View {
        Group {
            if refreshing {
                Spinner()
            } else {
                Button(L10n.tr("Refresh")) { Task { await reload(refresh: true) } }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.secondary)
            }
        }
    }

    /// The agent's logins to read from: the default one, then each login profile (an API key one reads the shared
    /// setup only).
    private var picker: some View {
        DropdownMenu { logins } label: {
            ChipLabel { Text(verbatim: profile?.name ?? defaultName) }
        }
    }

    private var logins: [MenuItem] {
        let own = MenuItem(defaultName, selected: login.isEmpty, verbatim: true) { picked = "" }
        let others: [MenuItem] = (backend.loginProfiles ?? []).map { profile in
            MenuItem(profile.name ?? L10n.tr("New login profile"), selected: login == profile.id, verbatim: true,
                     detail: profile.kind == .apiKey ? L10n.tr("Shared setup only") : nil) { picked = profile.id }
        }
        return [own] + others
    }

    private var defaultName: String { backend.defaultLoginProfile?.name ?? L10n.tr("Default login") }

    /// Asks the host for the login on screen; an answer for a login picked since lands in the cache for its own
    /// login and is not shown here.
    private func reload(refresh: Bool) async {
        let asked = login
        failed = false
        refreshing = refresh
        defer { if login == asked { refreshing = false } }
        do {
            _ = try await model.agentMcp(backend.id, loginProfile: asked, refresh: refresh)
        } catch is CancellationError {
        } catch {
            if login == asked { failed = true }
        }
    }
}
