import CodyncKit
import SwiftUI

/// Above the agents while some of them run on Node.js and the computer has none: one place
/// to add Codync's copy for all of them.
struct NodeNotice: View {
    let add: () -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(alignment: .top, spacing: Space.s12) {
            Image(systemName: "shippingbox")
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .padding(.top, Space.s2)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.s10) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr("Node.js isn't on {name}").replacingOccurrences(of: "{name}", with: model.hostName)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                    Text(L10n.tr("Some agents need it to run. Codync can add a copy just for them."))
                        .font(.caption)
                        .foregroundStyle(Palette.secondary)
                }
                // Compact on a phone: under the text, so the text keeps the row's width.
                Button(L10n.tr("Add Node.js"), action: add)
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.onAccent)
                    .padding(.horizontal, Space.s14)
                    .padding(.vertical, Space.s8)
                    .background(Palette.accentFill, in: Capsule())
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.s14)
        .padding(.vertical, Space.s12)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .transition(.opacity)
    }
}

/// Getting an agent ready on the computer: install it, add Node.js when it runs on Node and
/// the computer has none, then sign in. Sign-in options come from the agent itself (ACP),
/// plus Codync's own command for CLIs it knows. Bots are made from New bot, not here.
struct AgentSheet: View {
    let initial: Backend
    /// Opened from a chat's sign-in request, whose agent refused a turn: the agent is asked
    /// again however signed in it looked.
    var recheck = false
    /// The request is for this login profile: its sign-in or key form opens, not a check of the computer's own login.
    var signInLoginProfile: String?
    /// Opens on the agent's login profiles (a model menu's Add login profile).
    var opensLogins = false
    /// The login whose MCP servers the login profiles page opens on: the bot's own, from its model menu.
    var loginProfile: String?
    /// Opens on its install's progress (a notice in Extensions).
    var opensInstall = false
    @Environment(BotStore.self) private var model
    @State private var route: SetupRoute?
    /// `signInLoginProfile`'s sign-in started in its Login profiles section, when its agent signs itself in: once per sheet.
    @State private var signInStarted = false
    @State private var auth: AgentAuth?
    @State private var checking = false
    @State private var authenticating: String?
    @State private var error: String?
    /// Who still uses this agent, by name, while the disable warning shows.
    @State private var disableUsers: [String]?
    @State private var confirmUninstall = false
    @State private var uninstalling = false
    /// Bumped when this agent's pin changes, so its row redraws (pins live in `UserDefaults`).
    @State private var pinRevision = 0

    /// Live: an install or sign-in updates the host's list.
    private var backend: Backend { model.hello?.backends.first { $0.id == initial.id } ?? initial }
    private var installed: Bool { backend.installed == true }
    private var curated: Bool { backend.curated == true }
    private var signedIn: Bool? { auth?.signedIn ?? backend.signedIn }
    /// It has run on this computer: its CLI is there, or an earlier check started it. Until then, a check
    /// can download it, so only Set up starts one.
    private var setUp: Bool { installed || backend.signedIn != nil || auth != nil }
    /// Managing this agent on the computer (an older host has neither the flag nor the methods).
    private var manage: Bool { model.hello?.agentManagement == true }
    private var pinned: Bool {
        let _ = pinRevision
        return PinnedAgents.contains(backend.id, computer: model.computer.id)
    }
    private var installing: AgentSetup? { model.agentSetups.latest(.install, for: backend.id) }
    private var addingNode: AgentSetup? { model.agentSetups.latest(.node, for: backend.id) }

    var body: some View {
        ZStack {
            if let route {
                routed(route).transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                VStack(spacing: 0) {
                    ModalHeader(backend.name)
                    overview
                }
                .transition(.move(edge: .leading).combined(with: .opacity))
            }
        }
        .frame(minWidth: 0, minHeight: 0)
        // One surface under every page, also while one slides in over another.
        .background(Palette.background)
        .codyncDialog(L10n.fill(L10n.tr("Disable {name}?"), ["name": backend.name]),
                      isPresented: Binding(get: { disableUsers != nil }, set: { if !$0 { disableUsers = nil } }),
                      message: disableUsers.map { L10n.fill(L10n.tr("{name} is still used by {users}. Bots already set to it keep running it."), ["name": backend.name, "users": $0.joined(separator: ", ")]) }) {
            let users = disableUsers
            return [DialogAction("Disable") {
                disableUsers = nil
                if users != nil { Task { await applyEnabled(false) } }
            }]
        }
        .codyncDialog(L10n.fill(L10n.tr("Uninstall {name}?"), ["name": backend.name]),
                      isPresented: $confirmUninstall,
                      message: L10n.fill(L10n.tr("This removes what Codync installed for {name} on {host}. Its sign-ins stay on this computer."), ["name": backend.name, "host": model.hostName])) {
            [DialogAction("Uninstall", destructive: true) { Task { await uninstall() } }]
        }
        // A known "signed in" needs no agent start; one set up asks the agent (which can't start
        // without its Node.js). Opening never downloads one: that waits for Set up.
        .task {
            switch backend.loginProfiles?.first(where: { $0.id == signInLoginProfile }) {
            case let profile? where profile.kind == .apiKey: go(.profileKeys(profile.id))
            case let profile? where !backend.loginProfilesSignInInBrowser: go(.terminal(nil, loginProfile: profile.id))
            default: break
            }
            if opensLogins, backend.loginProfiles != nil { go(.logins) }
            if opensInstall { go(backend.needsNode && installing == nil ? .node : .install) }
            if recheck || (setUp && backend.signedIn != true), !backend.needsNode { await check() }
        }
        .onChange(of: route) { old, new in
            // Back from a terminal or key form: see what changed, for the login it was about.
            guard new == nil, let old else { return }
            Task {
                switch old {
                case .terminal(_, let loginProfile?): await checkLoginProfile(loginProfile)
                // Its save already brought the new list; the login profiles page checks its own.
                case .profileKeys, .logins: break
                // An install still running has changed nothing yet; its end reads the agents again.
                case .install where installing?.isLive == true, .node where addingNode?.isLive == true: break
                default: await check()
                }
            }
        }
    }

    @ViewBuilder private func routed(_ route: SetupRoute) -> some View {
        let back = { withAnimation(Motion.layout) { self.route = nil } }
        switch route {
        case .install: InstallSheet(backend: backend, step: .install, back: back)
        case .node: InstallSheet(backend: backend, step: .node, back: back)
        case .terminal(let method, let loginProfile): SetupTerminalView(backend: backend, method: method, loginProfile: loginProfile, back: back)
        case .keys(let method): AgentKeysForm(backend: backend, method: method, saved: auth?.savedEnv ?? [], back: back) { auth = $0 }
        case .logins:
            VStack(spacing: 0) {
                ScreenHeader {
                    BackButton(action: back).keyboardShortcut(.cancelAction)
                } title: {
                    Text(L10n.tr("Login profiles")).font(.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                } trailing: {
                    EmptyView()
                }
                CardForm { AgentLogins(backend: backend, openSetup: back, loginProfile: loginProfile) }
            }
        case .profileKeys(let id):
            if let profile = backend.loginProfiles?.first(where: { $0.id == id }) {
                LoginProfileKeysForm(backend: backend, profile: profile, back: back)
            }
        }
    }

    private func go(_ route: SetupRoute) {
        withAnimation(Motion.layout) { self.route = route }
    }

    private var overview: some View {
        CardForm {
            CardSection {
                HStack(spacing: Space.s14) {
                    AgentIcon(registry: backend.registry ?? backend.id, size: 30)
                        .frame(width: 52, height: 52)
                        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(52), style: .continuous))
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(backend.name).font(.title3.weight(.semibold))
                        if let d = backend.description, !d.isEmpty {
                            Text(L10n.tr(d)).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(3)
                        }
                    }
                }
                .padding(.vertical, Space.s4)
            }
            if curated {
                CardSection {
                    SetupStepRow(
                        number: 1,
                        title: "Install",
                        detail: installed
                            ? "Installed on \(model.hostName)."
                            : installing?.statusPhrase
                            ?? (backend.canInstall == true ? "Runs the official installer on \(model.hostName)." : backend.installHint),
                        done: installed,
                        action: installed || backend.canInstall != true ? nil
                            : (installing?.isLive == true ? "Show" : installing?.state == .failed ? "Details" : "Install", { go(.install) })
                    )
                }
            }
            if backend.node != nil {
                CardSection {
                    SetupStepRow(
                        number: curated ? 2 : 1,
                        title: "Node.js",
                        detail: !backend.needsNode ? "Added on \(model.hostName)."
                            : (addingNode?.isLive == true ? addingNode?.statusPhrase : nil) ?? "\(backend.name) runs on Node.js. Codync adds its own copy.",
                        done: !backend.needsNode,
                        action: backend.needsNode ? (addingNode?.isLive == true ? "Show" : "Add", { go(.node) }) : nil
                    )
                }
            }
            CardSection {
                if manage {
                    HStack(spacing: Space.s12) {
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(L10n.tr("Enabled")).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                            Text(L10n.tr("When off, it's hidden from the agent pickers. Bots already set to it keep running it."))
                                .font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(3)
                        }
                        Spacer(minLength: Space.s8)
                        Toggle(L10n.tr("Enabled"), isOn: Binding(get: { backend.isEnabled }, set: { Task { await toggleEnabled($0) } }))
                            .labelsHidden()
                            .toggleStyle(.codync)
                    }
                }
                SetupOptionRow(title: pinned ? "Unpin agent" : "Pin agent",
                               detail: "Shown first in Extensions on this device.",
                               icon: pinned ? "pin.slash" : "pin") {
                    PinnedAgents.toggle(backend.id, computer: model.computer.id)
                    pinRevision += 1
                }
                if manage, backend.canUninstall {
                    SetupOptionRow(title: "Uninstall",
                                   detail: L10n.fill(L10n.tr("Removes what Codync installed for it on {host}. Sign-ins stay."), ["host": model.hostName]),
                                   icon: "trash", busy: uninstalling) { confirmUninstall = true }
                }
            }
            signInSection
            if let profiles = backend.loginProfiles, askedLoginProfile == nil {
                CardSection(footer: "Other accounts or API keys this agent can run on. A bot picks one under Agent in its settings.") {
                    SetupOptionRow(title: "Login profiles",
                                   detail: L10n.fill(L10n.tr("{count} besides the default one"), ["count": String(profiles.count)]),
                                   icon: "person.2") { go(.logins) }
                }
            }
            // An agent with login profiles shows what it brings under its default login, on Login profiles.
            if backend.loginProfiles == nil { AgentBrings(backend: backend) }
            if let error {
                CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
            }
        }
    }

    private var browserNote: String? {
        signedIn != true && auth?.methods.contains(where: { $0.kind == .agent }) == true
            ? "Browser sign-ins open on \(model.hostName) itself. Away from it? Use Remote screen to finish there."
            : nil
    }

    /// The login profile a chat's sign-in request is about, when this agent has it.
    private var askedLoginProfile: LoginProfile? { backend.loginProfiles?.first { $0.id == signInLoginProfile } }

    /// Opened for a login profile, the sign-in shows among the agent's login profiles; otherwise as its Sign in step,
    /// the login profiles a page of their own.
    @ViewBuilder private var signInSection: some View {
        if askedLoginProfile != nil {
            LoginProfiles(backend: backend, status: statusText, checking: checking, check: { Task { await check() } },
                          signIn: { go(.terminal(nil, loginProfile: $0)) }, editKeys: { go(.profileKeys($0)) },
                          signInNow: signInStarted ? nil : signInLoginProfile, signInStarted: { signInStarted = true }) {
                signInOptions
                if let browserNote {
                    Text(L10n.tr(browserNote)).font(.footnote).foregroundStyle(Palette.secondary)
                }
            }
        } else {
            CardSection(footer: browserNote) {
                HStack(spacing: 0) {
                    SetupStepRow(
                        number: 1 + (curated ? 1 : 0) + (backend.node != nil ? 1 : 0),
                        title: "Sign in",
                        detail: statusText,
                        done: signedIn == true,
                        action: nil
                    )
                    CheckAgain(checking: checking) { Task { await check() } }
                }
                signInOptions
            }
        }
    }

    /// What the agent says about its sign-in, and the ways to sign the computer's own login in.
    @ViewBuilder private var signInOptions: some View {
        if signedIn != true, let detail = auth?.detail, !detail.isEmpty {
            Text(detail).font(.footnote).foregroundStyle(Palette.secondary).textSelection(.enabled)
        }
        // A registry agent downloads on its first start; an app's own CLI comes from Install above.
        if !setUp, !curated, !checking, !backend.needsNode {
            optionRow("Set up", detail: "Downloads \(backend.name) on \(model.hostName) if it needs to, then checks its sign-in.",
                      icon: "arrow.down.circle") {
                Task { await check() }
            }
        }
        // Some CLIs drop the current sign-in the moment a new one starts: no options once signed in.
        if signedIn != true, !checking {
            if auth?.login == true {
                optionRow("Sign in", detail: "In a terminal on \(model.hostName). Links open here.", icon: "terminal") {
                    go(.terminal(nil, loginProfile: nil))
                }
            }
            ForEach(auth?.methods ?? []) { m in
                switch m.kind {
                case .terminal?:
                    optionRow(m.name, detail: m.description ?? "In a terminal on \(model.hostName).", icon: "terminal") {
                        go(.terminal(m, loginProfile: nil))
                    }
                case .envVar?:
                    optionRow(m.name, detail: m.description ?? "Saved on \(model.hostName) only.", icon: "key") {
                        go(.keys(m))
                    }
                case .agent?, nil:
                    optionRow(
                        m.name,
                        detail: authenticating == m.id
                            ? "Finish signing in in the browser on \(model.hostName)…"
                            : m.description ?? "Opens a browser on \(model.hostName).",
                        icon: "safari",
                        busy: authenticating == m.id
                    ) {
                        Task { await authenticate(m) }
                    }
                }
            }
        }
    }

    private var statusText: String {
        if checking { return auth == nil ? "Checking with \(backend.name)… The first check can download it." : "Checking…" }
        if !setUp, !backend.needsNode { return curated ? "Install it first." : "Not set up on \(model.hostName) yet." }
        switch signedIn {
        case true?: return "Signed in."
        case _ where backend.needsNode: return "Add Node.js first."
        case false?: return "Not signed in yet."
        case nil: return "Couldn't tell. Skip this if you've already signed in on \(model.hostName)."
        }
    }

    private func optionRow(_ title: String, detail: String, icon: String, busy: Bool = false, action: @escaping () -> Void) -> some View {
        SetupOptionRow(title: title, detail: detail, icon: icon, busy: busy, action: action)
            .disabled(authenticating != nil)
    }

    private func check() async {
        guard let client = model.client, !checking else { return }
        checking = true
        defer { checking = false }
        do {
            auth = try await client.agentAuth(backend.id)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        await model.refreshBackends()
    }

    private func applyEnabled(_ on: Bool) async {
        do {
            try await model.setAgentEnabled(backend.id, enabled: on)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Turning an agent off is allowed while bots use it (they keep running on it), but says who they are first.
    private func toggleEnabled(_ on: Bool) async {
        guard on else {
            do {
                let users = try await model.agentUsage(backend.id)
                if !users.isEmpty {
                    disableUsers = users
                    return
                }
            } catch {
                self.error = error.localizedDescription
                return
            }
            await applyEnabled(false)
            return
        }
        await applyEnabled(true)
    }

    private func uninstall() async {
        uninstalling = true
        defer { uninstalling = false }
        do {
            try await model.uninstallAgent(backend.id)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func checkLoginProfile(_ loginProfile: String) async {
        do {
            try await model.checkLoginProfile(backend.id, loginProfile: loginProfile)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func authenticate(_ m: AuthMethod) async {
        guard let client = model.client else { return }
        authenticating = m.id
        defer { authenticating = nil }
        do {
            auth = try await client.agentAuthenticate(backend.id, method: m.id)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        await model.refreshBackends()
    }
}

private enum SetupRoute: Hashable {
    case install
    case node
    /// `loginProfile`: the login profile it signs in; nil for the computer's own.
    case terminal(AuthMethod?, loginProfile: String?)
    case keys(AuthMethod)
    /// The key form of an API key login profile (its id).
    case profileKeys(String)
    /// The agent's login profiles.
    case logins
}

/// Asks the agent about its sign-in again; an orb while it's asked.
struct CheckAgain: View {
    let checking: Bool
    let check: () -> Void

    var body: some View {
        if checking {
            ThinkingOrb(state: .connecting, size: 16, color: Palette.secondary)
        } else {
            Button(L10n.tr("Check again"), systemImage: "arrow.clockwise", action: check)
                .labelStyle(.iconOnly)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.secondary)
                .help("Check again")
        }
    }
}

/// One way forward in an agent's setup: a titled row that opens the next step (with a `detail`), or one that acts
/// where it is (without).
struct SetupOptionRow: View {
    let title: String
    var detail: String?
    let icon: String
    var busy = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.s12) {
                Image(systemName: icon)
                    .font(.body)
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 26)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr(title)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    if let detail {
                        Text(L10n.tr(detail)).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(3)
                    }
                }
                Spacer(minLength: Space.s8)
                if busy {
                    ThinkingOrb(size: 16, color: Palette.secondary)
                } else if detail != nil {
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// The button at the end of a setup row: what that row's step does next.
struct StepAction: View {
    let label: String
    let action: () -> Void

    var body: some View {
        Button(L10n.tr(label), action: action)
            .buttonStyle(.plain)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Palette.text)
            .padding(.horizontal, Space.s14)
            .padding(.vertical, Space.s8)
            .background(Palette.bubbleAgent, in: Capsule())
            .fixedSize()
    }
}

/// Keys an agent reads from its environment, kept on the computer.
private struct AgentKeysForm: View {
    let backend: Backend
    let method: AuthMethod
    let saved: [String]
    let back: () -> Void
    let done: (AgentAuth) -> Void
    @Environment(BotStore.self) private var model
    @State private var values: [String: String] = [:]
    @State private var saving = false
    @State private var error: String?

    private var vars: [AuthMethod.Var] { method.vars ?? [] }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(L10n.tr(method.name)).font(.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
            } trailing: {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") { save(values.filter { !$0.value.isEmpty }) }
                        .disabled(vars.contains { !$0.optional && (values[$0.name] ?? "").isEmpty && !saved.contains($0.name) })
                }
            }
            form
        }
        .background(Palette.background)
    }

    private var form: some View {
        CardForm {
            VStack(alignment: .leading, spacing: Space.s6) {
                CardSection(method.name) {
                    ForEach(vars, id: \.name) { v in
                        VStack(alignment: .leading, spacing: Space.s4) {
                            let prompt = Text(saved.contains(v.name) ? "Saved (type to replace)" : v.name)
                            Group {
                                if v.secret {
                                    SecureField(v.label, text: binding(v.name), prompt: prompt)
                                } else {
                                    TextField(v.label, text: binding(v.name), prompt: prompt)
                                }
                            }
                            .plainTextInput()
                            Text(v.label + (v.optional ? " (optional)" : "")).font(.caption).foregroundStyle(Palette.secondary)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: Space.s6) {
                    if let d = method.description { Text(d) }
                    Text(L10n.tr("Saved on \(model.hostName) only and given to \(backend.name) when it starts."))
                    if let link = method.link, let url = URL(string: link) {
                        WebLink("Get a key", url: url)
                    }
                }
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
                .padding(.horizontal, Space.s4)
            }
            if !saved.isEmpty {
                CardSection {
                    Button(L10n.tr("Remove saved keys"), role: .destructive) {
                        save(Dictionary(uniqueKeysWithValues: vars.map { ($0.name, "") }))
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.danger)
                }
            }
            if let error {
                CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger) }
            }
        }
        .textFieldStyle(.plain)
    }

    private func binding(_ name: String) -> Binding<String> {
        Binding(get: { values[name] ?? "" }, set: { values[name] = $0 })
    }

    private func save(_ vars: [String: String]) {
        guard let client = model.client else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                done(try await client.setAgentEnv(backend.id, vars: vars))
                back()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}

private struct SetupStepRow: View {
    let number: Int
    let title: String
    let detail: String
    let done: Bool
    let action: (label: String, run: () -> Void)?

    var body: some View {
        HStack(spacing: Space.s12) {
            // The step reads as one element; its action stays a button of its own.
            HStack(spacing: Space.s12) {
                ZStack {
                    Circle().fill(done ? Palette.accentFill : Palette.bubbleAgent)
                    if done {
                        Image(systemName: "checkmark").font(.caption.weight(.bold)).foregroundStyle(Palette.onAccent)
                    } else {
                        Text(L10n.tr("\(number)")).font(.caption.weight(.semibold)).foregroundStyle(Palette.secondary)
                    }
                }
                .frame(width: 26, height: 26)
                .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(L10n.tr(title)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    Text(L10n.tr(detail)).font(.subheadline).foregroundStyle(Palette.secondary).textSelection(.enabled)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityValue(done ? "Done" : "")
            Spacer(minLength: Space.s8)
            if let action {
                StepAction(label: action.label, action: action.run)
            }
        }
        .padding(.vertical, Space.s4)
    }
}
