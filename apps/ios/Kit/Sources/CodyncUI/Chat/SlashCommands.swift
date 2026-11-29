import CodyncKit

/// A command in the composer's `/` list.
struct SlashCommand: Identifiable, Equatable {
    /// `agent`: one of the agent's own commands, with the agent that lists it (its logo marks the row).
    enum Action: Hashable { case fast, side, skill(String), agent(name: String, agent: String) }

    /// What follows the `/`.
    let name: String
    let icon: String
    let title: String
    let detail: String
    let warning: Bool
    let action: Action

    var id: Action { action }
}

/// The composer's `/` commands, listed while the draft is just `/partial`, the same in a group: Fast mode runs here
/// through the host's `updateBot` (a group's on each member; a new session is in the bot's menu); a skill fills in `/<id> `, and the host turns that message into "read this skill first"
/// (`host/src/market/skills.rs` `expand_command`). A bot's own chat then lists its agent's commands (`agentCommands`),
/// which fill in `/<name> ` and reach the agent as typed. docs/features/marketplace.md, "Commands".
enum SlashCommands {
    /// The command name being typed after a leading `/`, before any space.
    static func query(_ draft: String) -> String? {
        guard draft.hasPrefix("/"), !draft.contains(where: \.isWhitespace) else { return nil }
        return String(draft.dropFirst())
    }

    /// Built-in commands, then the skills the bot has on (a group's: any member's), whose name or
    /// title holds `query`, then a bot's agent's own commands whose name holds it. `members` are a group's bots;
    /// `hostVersion` is the computer's host's.
    static func list(for bot: Bot?, members: [Bot] = [], query: String, skills: [InstalledSkill], hostVersion: String? = nil) -> [SlashCommand] {
        guard let bot else { return [] }
        let owners = bot.isGroup ? members : [bot]
        let own = skills.filter { skill in owners.contains { $0.skills.contains(skill.id) } }.map {
            SlashCommand(name: $0.id, icon: "book.pages", title: $0.name, detail: $0.description, warning: false, action: .skill($0.id))
        }
        let codync = (builtIn(bot, members: members, hostVersion: hostVersion) + own).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) || $0.title.localizedCaseInsensitiveContains(query)
        }
        let agent = bot.isGroup ? [] : bot.agentCommands.map {
            SlashCommand(name: $0.name, icon: "", title: $0.name, detail: $0.description.isEmpty ? $0.hint ?? "" : $0.description,
                         warning: false, action: .agent(name: $0.name, agent: bot.runningAgent))
        }
        return codync + agent.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
    }

    /// The list in runs by where each command comes from: Codync (`agent` nil), or the agent that lists it.
    static func groups(_ commands: [SlashCommand]) -> [(agent: String?, commands: [SlashCommand])] {
        commands.reduce(into: []) { groups, command in
            let agent: String? = if case .agent(_, let agent) = command.action { agent } else { nil }
            if groups.last?.agent == agent, !groups.isEmpty {
                groups[groups.count - 1].commands.append(command)
            } else {
                groups.append((agent, [command]))
            }
        }
    }

    /// A draft that is just a built-in command (`/fast`): sending it runs the command.
    static func builtIn(for bot: Bot?, members: [Bot] = [], draft: String, hostVersion: String? = nil) -> SlashCommand? {
        guard let bot, let name = query(draft.trimmingCharacters(in: .whitespacesAndNewlines)) else { return nil }
        return builtIn(bot, members: members, hostVersion: hostVersion).first { $0.name == name }
    }

    /// The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's.
    static let sideHost = "2.55.0"

    /// Fast mode, while the bot (or a member of the group) shows it; in a bot's own chat, then a side question.
    private static func builtIn(_ bot: Bot, members: [Bot], hostVersion: String?) -> [SlashCommand] {
        if bot.isGroup {
            let group = GroupFastMode(members)
            return group.members.isEmpty ? [] : [fast(group.detail, group.state)]
        }
        let own = bot.fastModeShown ? [fast(bot.fastModeDetail, bot.fastModeState)] : []
        // A host command: one read-only question from the chat so far; a group has no single chat to ask about.
        guard hostVersion.map({ !AppVersion.isBelow($0, sideHost) }) ?? true else { return own }
        return own + [SlashCommand(name: "side", icon: "questionmark.circle", title: "Side question",
                                   detail: "Ask one question about the chat so far, without tools or a new turn (Claude Code bots)",
                                   warning: false, action: .side)]
    }

    private static func fast(_ detail: String, _ state: Bot.FastModeState) -> SlashCommand {
        SlashCommand(name: "fast", icon: "bolt", title: "Fast mode", detail: detail, warning: state == .refused, action: .fast)
    }
}

/// The `@partial` being typed at the end of a group's draft, if any. A member's full name and its space end it, so the
/// list doesn't stay up for a longer name that holds this one.
func mentionQuery(_ draft: String, members: [Bot]) -> String? {
    guard let at = draft.lastIndex(of: "@") else { return nil }
    if at > draft.startIndex, !draft[draft.index(before: at)].isWhitespace { return nil }
    let query = String(draft[draft.index(after: at)...])
    if query.first?.isWhitespace == true || query.contains(where: \.isNewline) || query.count > 24 { return nil }
    return members.contains { query.lowercased() == "\($0.name.lowercased()) " } ? nil : query
}
