import CodyncKit
import Foundation

extension BotStore {
    public func refreshPlugins() async {
        guard let client else { return }
        async let c = client.connectors()
        async let s = client.skills()
        if let c = try? await c { installedConnectors = c }
        if let s = try? await s { installedSkills = s }
    }

    /// Whether the catalog connector `registryName` is installed: rows read Added from what's installed now, not
    /// the `installed` flag on a catalog page loaded earlier, so a removal shows at once.
    func hasConnector(registryName: String) -> Bool {
        installedConnectors.contains { $0.registryName == registryName }
    }

    /// Whether the catalog skill is installed (rows read Added from what's installed now, like connectors).
    func hasSkill(_ skill: MarketSkill) -> Bool {
        installedSkills.contains { $0.id == skill.installedSkillId }
    }

    public func marketConnectors(search: String, cursor: String? = nil) async throws -> (items: [MarketConnector], next: String?) {
        try await ready().marketConnectors(search: search, cursor: cursor)
    }

    public func marketSkills() async throws -> [MarketSkill] {
        try await ready().marketSkills()
    }

    @discardableResult
    public func installConnector(_ item: MarketConnector, option: String, inputs: [String: String]) async throws -> InstalledConnector {
        let c = try await ready().installConnector(registryName: item.name, option: option, inputs: inputs)
        await refreshPlugins()
        return c
    }

    @discardableResult
    public func addConnector(name: String, command: String?, url: String?, env: [String: String], headers: [String: String]) async throws -> InstalledConnector {
        let c = try await ready().addConnector(name: name, command: command, url: url, env: env, headers: headers)
        await refreshPlugins()
        return c
    }

    public func importConnectors(config: String) async throws -> [InstalledConnector] {
        let added = try await ready().importConnectors(config: config)
        await refreshPlugins()
        return added
    }

    public func connectorSignIn(_ id: String) async throws -> ConnectorSignIn {
        try await ready().connectorSignIn(id)
    }

    public func finishConnectorSignIn(state: String, code: String?, error: String?) async throws {
        try await ready().finishConnectorSignIn(state: state, code: code, error: error)
        await refreshPlugins()
    }

    /// Waits while the user signs in in the computer's browser (the host catches the return).
    /// A connector set up with a token reads `none` until then, and a refused one still reads `signedIn`, so this
    /// waits for the finished sign-in itself (`signInFinished`: signed in, the refusal cleared).
    public func waitForSignIn(_ id: String) async throws {
        for _ in 0..<150 {
            try await Task.sleep(for: .seconds(2))
            await refreshPlugins()
            if installedConnectors.first(where: { $0.id == id })?.signInFinished == true { return }
        }
    }

    /// Whether the computer's host has an installed connector's page; an older one's rows don't open.
    var opensConnectorPage: Bool {
        hostVersion.map { !AppVersion.isBelow($0.version, connectorPageHost) } ?? false
    }

    /// An installed connector's page; the host starts the connector to list its tools (up to a minute and more).
    func connectorDetails(_ id: String) async throws -> ConnectorDetails {
        try await ready().connectorDetails(id)
    }

    public func removeConnector(_ id: String) async throws {
        try await ready().removeConnector(id)
        await refreshPlugins()
    }

    public func installSkill(source: String) async throws {
        try await ready().installSkill(source: source)
        await refreshPlugins()
    }

    public func addSkill(name: String, description: String, instructions: String) async throws {
        try await ready().addSkill(name: name, description: description, instructions: instructions)
        await refreshPlugins()
    }

    public func removeSkill(_ id: String) async throws {
        try await ready().removeSkill(id)
        await refreshPlugins()
    }

    func skillDetails(_ skill: SkillRef) async throws -> String {
        try await ready().skillDetails(skill.request)
    }

    /// What `backend` already has in the user's home.
    public func agentBrings(_ backend: String) async throws -> AgentGear {
        try await ready().agentGear(backend: backend)
    }

    /// The MCP servers `backend` reaches under `loginProfile` ("" is the default login), kept for the next ask.
    func agentMcp(_ backend: String, loginProfile: String, refresh: Bool = false) async throws -> AgentMcp {
        let profile = loginProfile.isEmpty ? nil : loginProfile
        let answer = try await ready().agentMcp(backend: backend, loginProfile: profile, refresh: refresh)
        keepAgentMcp(answer, for: AgentLogin(backend: backend, loginProfile: profile))
        return answer
    }

    /// The agent list a reply carries replaces the one on screen. The reply is awaited before this is called:
    /// `hello?.backends = try await …` tells the screens of the change as the request leaves, so they draw the old
    /// list again and miss the new one.
    private func showBackends(_ backends: [Backend]) {
        hello?.backends = backends
    }

    /// A new login profile for `backend`: an account one's sign-in follows, an API key one's key form.
    func addLoginProfile(_ backend: String, kind: LoginProfile.Kind) async throws -> LoginProfile {
        let added = try await ready().addLoginProfile(backend, kind: kind)
        showBackends(added.backends)
        return added.loginProfile
    }

    /// After a login profile's sign-in terminal closes: whether it went through, and as whom.
    func checkLoginProfile(_ backend: String, loginProfile: String) async throws {
        showBackends(try await ready().loginProfileAuth(backend, loginProfile: loginProfile))
    }

    /// For an agent that signs its login profiles in itself: waits for the browser sign-in on the computer.
    func signInLoginProfile(_ backend: String, loginProfile: String) async throws {
        showBackends(try await ready().signInLoginProfile(backend, loginProfile: loginProfile))
    }

    /// Names a login profile (`loginProfile` nil: the default one); an empty name clears it.
    func renameLoginProfile(_ backend: String, loginProfile: String?, name: String) async throws {
        showBackends(try await ready().renameLoginProfile(backend, loginProfile: loginProfile, name: name))
    }

    /// Offers an agent for new picks, or hides it from the pickers. Throws the host's words on failure.
    func setAgentEnabled(_ backend: String, enabled: Bool) async throws {
        showBackends(try await ready().setAgentEnabled(backend, enabled: enabled))
    }

    /// Who still uses an agent, by name: the warning before disabling one.
    func agentUsage(_ backend: String) async throws -> [String] {
        try await ready().agentUsage(backend)
    }

    /// Removes everything Codync installed for an agent on this computer. Throws the host's words while
    /// something still uses it.
    func uninstallAgent(_ backend: String) async throws {
        showBackends(try await ready().uninstallAgent(backend))
    }

    /// Fails, in words to show, while something still uses the login profile.
    func removeLoginProfile(_ loginProfile: String) async throws {
        showBackends(try await ready().removeLoginProfile(loginProfile))
    }

    /// Saves an API key login profile's typed values (an empty one removes its variable) and imports `importing`
    /// from the computer's login shell.
    func setLoginProfileKeys(_ loginProfile: String, vars: [String: String] = [:], importing: [String] = []) async throws {
        showBackends(try await ready().setLoginProfileKeys(loginProfile, vars: vars, importing: importing))
    }

    /// The variable names the computer's login shell has, to import.
    func loginShellVariables() async throws -> [String] {
        try await ready().loginShellVariables()
    }

    /// Re-detects agents on the computer (after an install or sign-in).
    public func refreshBackends() async {
        guard let client, let backends = try? await client.refreshBackends() else { return }
        hello?.backends = backends
    }
}
