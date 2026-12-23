import CodyncKit
import SwiftUI

/// The MCP servers an agent reaches under one of its logins (`agentMcp`), read only: the login's own account
/// connectors, then the setup every login shares. Picking another login reloads this card alone; what was read shows
/// again at once.
struct AgentMcpCard: View {
    let backend: Backend
    @Environment(BotStore.self) private var model
    /// The login shown ("" is the default login): the bot's own when opened from one.
    @State private var picked: String
    @State private var failed = false
    @State private var refreshing = false
    /// Incremented to trigger a user-requested refresh through `.task(id:)`, cancelling any earlier read.
    @State private var refreshRound = 0

    init(backend: Backend, initialLoginProfile: String? = nil) {
        self.backend = backend
        _picked = State(initialValue: initialLoginProfile ?? "")
    }

    /// `picked`, unless that login profile was removed.
    private var login: String { backend.loginProfiles?.contains { $0.id == picked } == true ? picked : "" }
    private var cached: AgentMcp? { model.agentMcp(for: AgentLogin(backend: backend.id, loginProfile: login.isEmpty ? nil : login)) }
    private var profile: LoginProfile? { backend.loginProfiles?.first { $0.id == login } }
    /// An account login that isn't signed in has no account connectors to read; API key profiles never ask to sign in.
    private var signedIn: Bool { profile.map { $0.signedIn || $0.kind == .apiKey } ?? (backend.signedIn != false) }

    var body: some View {
        CardSection("MCP servers") {
            VStack(alignment: .leading, spacing: Space.s14) { content }
        } accessory: { picker }
        .animation(Motion.fade, value: cached)
        // Loaded again when the computer comes back online or the user taps Refresh; SwiftUI cancels superseded tasks.
        .task(id: TaskKey(backend: backend.id, login: login, online: model.connection == .online, round: refreshRound)) {
            await reload(refresh: refreshRound > 0)
        }
    }

    @ViewBuilder private var content: some View {
        if let cached {
            AgentMcpGroup(title: backend.id == "codex" ? "This login's account · ChatGPT apps" : "This login's account",
                          servers: signedIn ? cached.servers(in: .account) : [],
                          empty: signedIn ? "No account connectors on this login" : "Sign in to see this login's connectors")
                .id("account/\(login)")
            AgentMcpGroup(title: "From shared setup", servers: cached.servers(in: .shared), empty: nil)
                .id("shared/\(login)")
            footer(cached)
        } else if failed {
            HStack(spacing: Space.s8) {
                Text(L10n.tr("Couldn't load this login's connectors.")).font(.footnote).foregroundStyle(Palette.danger)
                Spacer(minLength: Space.s8)
                refreshButton
            }
        } else {
            AgentMcpSkeleton()
        }
    }

    private func footer(_ answer: AgentMcp) -> some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            HStack(spacing: Space.s6) {
                if answer.checkedAt > 0 {
                    let ago = Date(milliseconds: answer.checkedAt).formatted(.relative(presentation: .numeric, unitsStyle: .abbreviated))
                    Text(L10n.fill(L10n.tr("Checked {time}"), ["time": ago]) + " ·")
                }
                refreshButton
            }
            .font(.caption)
            .foregroundStyle(Palette.tertiary)
            if failed {
                Text(L10n.tr("Couldn't load this login's connectors.")).font(.caption).foregroundStyle(Palette.danger)
            }
        }
    }

    private var refreshButton: some View {
        Group {
            if refreshing {
                Spinner()
            } else {
                Button(L10n.tr("Refresh")) { refreshRound += 1 }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.secondary)
            }
        }
    }

    /// The agent's logins to read from: the default one, then each login profile (an API key one reads the shared
    /// setup only).
    private var picker: some View {
        let chipTitle = profile.map { $0.name ?? L10n.tr("New login profile") } ?? defaultName
        return DropdownMenu { logins } label: {
            ChipLabel { Text(verbatim: chipTitle) }
        }
    }

    private var logins: [MenuItem] {
        let own = MenuItem(defaultName, selected: login.isEmpty, verbatim: true) { select("") }
        let others: [MenuItem] = (backend.loginProfiles ?? []).map { profile in
            MenuItem(profile.name ?? L10n.tr("New login profile"), selected: login == profile.id, verbatim: true,
                     detail: profile.kind == .apiKey ? L10n.tr("Shared setup only") : nil) { select(profile.id) }
        }
        return [own] + others
    }

    private func select(_ id: String) {
        picked = id
        refreshRound = 0
    }

    private var defaultName: String { backend.defaultLoginProfile?.name ?? L10n.tr("Default login") }

    /// Asks the host for the login on screen; SwiftUI cancels this task if the login changes or the view closes.
    private func reload(refresh: Bool) async {
        // Another login's failure never stands for this one, offline too.
        failed = false
        guard model.connection == .online else {
            refreshing = false
            return
        }
        let asked = login
        refreshing = refresh
        defer { if login == asked { refreshing = false } }
        do {
            _ = try await model.agentMcp(backend.id, loginProfile: asked, refresh: refresh)
        } catch is CancellationError {
        } catch {
            if login == asked { failed = true }
        }
    }

    private struct TaskKey: Hashable {
        var backend: String
        var login: String
        var online: Bool
        var round: Int
    }
}
