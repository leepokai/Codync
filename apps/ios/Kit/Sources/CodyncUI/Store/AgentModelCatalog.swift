import CodyncKit
import SwiftUI

/// One agent login's model list as its computer's host has it, for the model pickers (`AgentModelPicker`,
/// `ModelPanel`): the list the computer gave last shows at once (`BotStore.models`, which the
/// host's `models` events keep current), and is asked for again when the computer, agent, login profile or link
/// changes. `retry` (the refresh) asks the computer to read it from the agent again. A `botId` asks for one saved
/// bot's permission modes (Antigravity's Turbo), which the computer only offers where that bot is eligible. A reply
/// with host-provided Turbo stays in this catalog and does not overwrite the shared model list (`BotStore.models`);
/// an older host's shared reply can still be kept there.
@Observable @MainActor final class AgentModelCatalog {
    private struct Scope: Equatable {
        let computerId: String
        let backend: String
        let loginProfile: String?
        let botId: String?
    }

    private(set) var loading = false
    private(set) var failure: String?
    var retry = 0
    private var login: AgentLogin?
    private var scope: Scope?
    private var scopedScope: Scope?
    private var scoped: AgentModels?
    @ObservationIgnored private weak var store: BotStore?
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var requestGeneration = 0

    private var sharedCatalog: AgentModels? {
        login.flatMap { store?.models(for: $0) }
    }

    private var matchedScoped: AgentModels? {
        guard let scope, scopedScope == scope else { return nil }
        return scoped
    }

    /// Models and per-model options always prefer the live shared catalog so background host updates show immediately.
    var catalog: AgentModels? { sharedCatalog ?? matchedScoped }
    /// Where the permission control reads its modes: the live shared list with a matching bot-scoped answer's Turbo added,
    /// so the agent's own modes stay current; the bot-scoped answer while there is no shared list.
    var modeCatalog: AgentModels? { sharedCatalog.map { $0.addingTurbo(from: matchedScoped) } ?? matchedScoped }

    /// What a view's `.task(id:)` loads the list on.
    func key(_ store: BotStore, backend: String, loginProfile: String?, botId: String? = nil) -> String {
        "\(store.computer.id)/\(backend)/\(loginProfile ?? "")/\(botId ?? "")/\(store.connection == .online)/\(retry)"
    }

    /// Loads `backend`'s models for `loginProfile`, showing the one it had meanwhile; `refresh` (or a `retry`) has the
    /// computer read them from the agent again. `animation` shows the new list. With `botId`, the answer is only for
    /// this catalog's permission choices: the shared list keeps the last unscoped answer.
    func load(_ store: BotStore, backend: String, loginProfile: String?, botId: String? = nil, refresh: Bool = false, animation: Animation?) async {
        let login = AgentLogin(backend: backend, loginProfile: loginProfile)
        let nextScope = Scope(computerId: store.computer.id, backend: backend, loginProfile: loginProfile, botId: botId)
        requestGeneration += 1
        let generation = requestGeneration
        self.store = store
        self.login = login
        if scope != nextScope {
            scope = nextScope
            scopedScope = nil
            scoped = nil
        }
        failure = nil
        loading = false
        // A custom command lists no models, only its permission modes (Ask me, Approve automatically): nothing to
        // say while offline.
        guard store.connection == .online, let client = store.client else {
            if catalog == nil, backend != "custom" { failure = "Connect to this computer to load its models. You can still enter a model ID." }
            return
        }
        let refresh = refresh || retry != asked
        asked = retry
        loading = true
        do {
            let response = try await client.agentModels(backend, loginProfile: loginProfile, refresh: refresh, botId: botId)
            try Task.checkCancellation()
            guard requestGeneration == generation, scope == nextScope else { return }
            withAnimation(animation) {
                if botId != nil {
                    scopedScope = nextScope
                    scoped = response
                    // An older host ignores `botId` and sends the shared list: keep that list usable here. Only
                    // Antigravity's has Turbo, under the id of a mode that never asks; another agent's is its shared one.
                    let turbo = backend == "antigravity" && response.modes?.contains(where: { $0.id == "bypassPermissions" }) == true
                    if !turbo {
                        store.keepModels(response, for: login)
                    }
                } else {
                    scopedScope = nil
                    scoped = nil
                    store.keepModels(response, for: login)
                }
            }
        } catch {
            guard !Task.isCancelled, requestGeneration == generation, scope == nextScope else { return }
            // An older host has no list for a custom command; its control then shows the mode it's in.
            if backend != "custom" { failure = "Couldn't load models: \(error.localizedDescription)" }
        }
        if requestGeneration == generation { loading = false }
    }
}
