/// One of an agent's own `/` commands, as the agent lists them (ACP `available_commands_update`).
public struct AgentCommand: Codable, Hashable, Sendable {
    /// Where a command comes from, for the symbol its row and capsule show (docs/design/visual-language.md, "Slash
    /// commands"; host `CommandSource`).
    public enum Source: String, Codable, Sendable { case command, skill, plugin, mcp }

    /// What follows the `/`.
    public var name: String
    public var description: String
    /// What to type after the name, for a command that takes input.
    public var hint: String?
    /// One of the agent's skills whose SKILL.md the host found: later in a message the host hands it to the agent
    /// ("read this first"), so it is listed and drawn as a skill mid-text too. A leading one runs as the agent's own.
    public var skill: Bool
    /// From a host older than `source` (or one this app doesn't know): `skill` if marked so, else `command`.
    public var source: Source

    public init(name: String, description: String = "", hint: String? = nil, skill: Bool = false, source: Source? = nil) {
        (self.name, self.description, self.hint, self.skill) = (name, description, hint, skill)
        self.source = source ?? (skill ? .skill : .command)
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        hint = try c.decodeIfPresent(String.self, forKey: .hint)
        skill = try c.decodeIfPresent(Bool.self, forKey: .skill) ?? false
        source = (try? c.decodeIfPresent(Source.self, forKey: .source)) ?? (skill ? .skill : .command)
    }
}
