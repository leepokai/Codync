import Foundation

/// Model identifiers and display names advertised by the selected computer's ACP agent.
public struct AgentModels: Decodable, Sendable {
    public struct Model: Decodable, Identifiable, Sendable {
        public let id: String
        public let name: String
        public let description: String?
        /// The model's own settings (effort, fast…); absent from hosts that don't list them.
        public let options: [Option]?
        public let optionsError: String?
        /// The provider it is listed under, from an agent with several (nil with one, and from older hosts).
        public let group: Group?
        /// What it's called away from its list.
        public var label: String { group?.label ?? name }
    }

    /// A model's provider: `name` heads its rows, `model` is what the row says there, and `label` names the model where
    /// no heading does (the closed picker).
    public struct Group: Decodable, Sendable {
        public let name: String
        public let model: String
        public let label: String
    }

    /// A row of a model picker: `name` as its row says it, under the heading of its `provider` (nil: none), and `label`
    /// as the closed picker says it.
    public struct Choice: Identifiable, Equatable, Sendable {
        public let id: String
        public let name: String
        public let label: String
        public let provider: String?

        init(id: String, name: String, label: String? = nil, provider: String? = nil) {
            self.id = id
            self.name = name
            self.label = label ?? name
            self.provider = provider
        }

        /// Whether a search for `query` finds it: by its name, or its provider's.
        public func matches(_ query: String) -> Bool {
            [L10n.tr(name), label, provider ?? ""].contains { $0.localizedCaseInsensitiveContains(query) }
        }
    }

    /// A model setting and the values the agent accepts.
    public struct Option: Decodable, Identifiable, Sendable {
        public struct Value: Decodable, Sendable {
            public let id: String
            public let name: String
        }

        public let id: String
        public let name: String
        public let values: [Value]
        public let `default`: String?
        public let kind: String?
        public var isReasoning: Bool {
            kind == "reasoning" || ["effort", "reasoning_effort", "reasoning-effort", "thought_level"].contains(id)
        }

        /// The level `selection` names, when this option lists it: a saved value it no longer lists counts as no override.
        public func level(_ selection: String?) -> Int? { selection.flatMap { id in values.firstIndex { $0.id == id } } }
        /// The agent's own level, when it names one of these.
        public var defaultLevel: Int? { level(`default`) }
        /// The level a slider shows: the chosen one, else the agent's own, else the middle one.
        public func restingLevel(_ selection: String?) -> Int { level(selection) ?? defaultLevel ?? max(0, values.count - 1) / 2 }
        /// What picking the listed level at `index` saves: no override on the agent's own level (so it keeps following
        /// the agent), else that level.
        public func selection(at index: Int) -> String? { index == defaultLevel ? nil : values[index].id }
    }

    public let models: [Model]
    public let currentModelId: String?
    /// The agent offers Fast mode (absent on older hosts).
    public let fastMode: Bool?
    public let defaultModelOptions: Bool?
    /// The agent's modes, its Auto mode first and listed as `auto`, or Codync's `ask` and `approveAll` for an agent
    /// without modes (nil from older hosts; empty from one before Codync listed its own).
    public let modes: [AgentMode]?
}

public extension AgentModels {
    /// This list with `scoped`'s Turbo (Antigravity's launch flag, offered per bot under the id of a mode that never
    /// asks) where it lacks it: what a bot's permission menu lists, the agent's own modes as current as this list.
    func addingTurbo(from scoped: AgentModels?) -> AgentModels {
        guard let turbo = scoped?.modes?.first(where: { $0.id == "bypassPermissions" }),
              modes?.contains(where: { $0.id == turbo.id }) != true else { return self }
        return AgentModels(models: models, currentModelId: currentModelId, fastMode: fastMode,
                           defaultModelOptions: defaultModelOptions, modes: (modes ?? []) + [turbo])
    }

    /// The agent's own "Default (recommended)" entry: the same choice as leaving the model unset.
    var agentDefault: Model? { models.first { $0.name.lowercased().hasPrefix("default") } }

    /// What a model picker lists (Android's `AgentModels.options`): Default first (id "", the model left unset, the
    /// agent's own default folded into it), the agent's other models, then `selection` when the agent doesn't list it.
    /// That one comes before the first provider's heading, when there are some. `catalog` nil (not loaded yet): Default
    /// and `selection`.
    static func choices(_ catalog: AgentModels?, selection: String?) -> [Choice] {
        let fallback = catalog?.agentDefault
        let available = (catalog?.models ?? []).filter { $0.id != fallback?.id }
        let current = available.first { $0.id == catalog?.currentModelId }?.label
        var result = [Choice(id: "", name: fallback?.name ?? current.map { "Default · \($0)" } ?? "Default")]
        result += available.map { Choice(id: $0.id, name: $0.group?.model ?? $0.name, label: $0.label, provider: $0.group?.name) }
        if let selection, !selection.isEmpty, selection != fallback?.id, !available.contains(where: { $0.id == selection }) {
            let grouped = available.contains { $0.group != nil }
            result.insert(Choice(id: selection, name: selection), at: grouped ? 1 : result.count)
        }
        return result
    }

    /// The provider headings over `choices`, each by the id of the row it stands above.
    static func headings(_ choices: [Choice]) -> [String: String] {
        var headings: [String: String] = [:]
        for (above, choice) in zip([nil] + choices.map(\.provider), choices) where choice.provider != above {
            headings[choice.id] = choice.provider
        }
        return headings
    }

    /// What a chip calls the model `id`: its name (a provider's model by its label), as the desktop's chip; an unlisted one
    /// by its id.
    func chipName(_ id: String) -> String { models.first { $0.id == id }?.label ?? id }

    /// The effort level `model` runs at with `options`, by its name, as the panel's slider rests (Android's
    /// `effortName`): nil where its settings have no effort.
    static func effortName(_ catalog: AgentModels?, model: String?, options: [String: String]) -> String? {
        guard let effort = settings(catalog, model: model).first(where: \.isReasoning), !effort.values.isEmpty else { return nil }
        return effort.values[effort.restingLevel(options[effort.id])].name
    }

    /// What a model chip says for `model` (the desktop's chip): the model's name (`default` for the agent's own), then
    /// the effort level it runs at. Before the list comes, the model's id.
    static func chipText(_ catalog: AgentModels?, model: String?, options: [String: String], default: String) -> String {
        let name = model.map { catalog?.chipName($0) ?? $0 } ?? `default`
        return [name, effortName(catalog, model: model, options: options).map { L10n.tr($0) }].compactMap(\.self).joined(separator: " · ")
    }

    /// `model` as a picker's list has it: "" for Default (unset, or the agent's own default).
    static func listValue(_ catalog: AgentModels?, model: String?) -> String {
        model == catalog?.agentDefault?.id ? "" : model ?? ""
    }

    /// The listed model `model` runs on: the agent's default (or current) one when unset.
    static func selected(_ catalog: AgentModels?, model: String?) -> Model? {
        catalog?.models.first { $0.id == (model ?? catalog?.agentDefault?.id ?? catalog?.currentModelId) }
    }

    /// The settings shown for `model`: none on Default unless the agent gives its default model settings.
    static func settings(_ catalog: AgentModels?, model: String?) -> [Option] {
        guard !listValue(catalog, model: model).isEmpty || catalog?.defaultModelOptions == true else { return [] }
        return selected(catalog, model: model)?.options ?? []
    }

    /// Whether Standard / Fast shows for `backend`: the agent offers it, it is on, or `bot`'s sessions on that agent do.
    static func showsFast(_ catalog: AgentModels?, backend: String, on: Bool, bot: Bot?) -> Bool {
        (backend != "custom" && catalog?.fastMode == true) || on || (bot?.backend == backend && bot?.fastModeShown == true)
    }
}
