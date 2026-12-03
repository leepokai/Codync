/// One of an agent's own `/` commands, as the agent lists them (ACP `available_commands_update`).
public struct AgentCommand: Codable, Hashable, Sendable {
    /// What follows the `/`.
    public var name: String
    public var description: String
    /// What to type after the name, for a command that takes input.
    public var hint: String?
    /// One of the agent's skills whose SKILL.md the host found: later in a message the host hands it to the agent
    /// ("read this first"), so it is listed and drawn as a skill mid-text too. A leading one runs as the agent's own.
    public var skill: Bool

    public init(name: String, description: String = "", hint: String? = nil, skill: Bool = false) {
        (self.name, self.description, self.hint, self.skill) = (name, description, hint, skill)
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        hint = try c.decodeIfPresent(String.self, forKey: .hint)
        skill = try c.decodeIfPresent(Bool.self, forKey: .skill) ?? false
    }
}
