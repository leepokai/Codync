import CodyncKit

/// A command in the composer's `/` list.
struct SlashCommand: Identifiable, Equatable {
    /// `agent`: one of the agent's own commands, with the agent that lists it (its logo marks the row); `skill`, one of
    /// its skills (`AgentCommand.skill`) the host hands to the agent later in the text too.
    enum Action: Hashable { case fast, side, newSession, plan, skill(String), agent(name: String, agent: String, skill: Bool) }

    /// What follows the `/`.
    let name: String
    let icon: String
    let title: String
    let detail: String
    let warning: Bool
    let action: Action

    var id: Action { action }

    /// A skill (Codync's, or the agent's own) is listed mid-text and drawn as a chip where its `/<id>` stands as its own
    /// word; other commands stay text.
    var isSkill: Bool {
        switch action {
        case .skill, .agent(_, _, skill: true): true
        case .fast, .side, .newSession, .plan, .agent: false
        }
    }

    /// One of Codync's skills, the only kind the host reads leading a message with more skills after it.
    var isCodyncSkill: Bool {
        if case .skill = action { true } else { false }
    }
}

/// The skills a chip may stand for, by id: Codync's, and the agent's own, which leading a message is a chip too but goes
/// to the agent as typed, so no skill after it counts. An array literal lists Codync's.
struct ChipSkills: Equatable, ExpressibleByArrayLiteral {
    var codync: Set<String>
    var agent: Set<String>

    init(codync: Set<String>, agent: Set<String> = []) {
        self.codync = codync
        self.agent = agent
    }

    init(arrayLiteral ids: String...) { self.init(codync: Set(ids)) }

    func contains(_ id: String) -> Bool { codync.contains(id) || agent.contains(id) }
}

/// A `/` being typed at the caret: the `/` starts the text or follows whitespace (so `and/or` and URLs don't count), no
/// whitespace between it and the caret, and the caret ends the text or sits before whitespace.
struct SlashTrigger: Equatable {
    /// Where the list may show: a draft that is just `/partial` lists everything; mid-text only skills, since built-in and
    /// agent commands only work at the start of a message.
    enum Place: Equatable { case wholeDraft, midText }

    /// The `/` and the name typed after it, up to the caret.
    let range: Range<String.Index>
    let query: String
    let place: Place

    /// The trigger at `caret` in `text`, if any.
    init?(_ text: String, caret: String.Index) {
        guard caret <= text.endIndex else { return nil }
        if caret < text.endIndex, !text[caret].isWhitespace { return nil }
        guard let slash = text[..<caret].lastIndex(where: { $0 == "/" || $0.isWhitespace }), text[slash] == "/" else { return nil }
        if slash > text.startIndex, !text[text.index(before: slash)].isWhitespace { return nil }
        range = slash..<caret
        query = String(text[text.index(after: slash)..<caret])
        place = slash == text.startIndex && caret == text.endIndex ? .wholeDraft : .midText
    }

    /// `text` with `/<name>` in place of what was typed, then a space unless whitespace already follows, and the caret
    /// after that space.
    func fill(_ name: String, in text: String) -> (text: String, caret: String.Index) {
        let spaced = range.upperBound < text.endIndex && text[range.upperBound].isWhitespace
        let before = String(text[..<range.lowerBound]) + "/\(name)" + (spaced ? String(text[range.upperBound]) : " ")
        let filled = before + text[(spaced ? text.index(after: range.upperBound) : range.upperBound)...]
        return (filled, filled.index(filled.startIndex, offsetBy: before.count))
    }
}

/// The composer's `/` commands, listed while the draft is just `/partial` (mid-text, after a space: the skills alone, the
/// agent's own among them), the same in a group: Fast mode runs here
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
    /// `hostVersion` is the computer's host's; `plans`, whether it opens plan threads (`hello.planThreads`).
    /// Mid-text (`place`), only the skills (the agent's own among them), and none on a host that reads a skill only at a
    /// message's start.
    static func list(for bot: Bot?, members: [Bot] = [], query: String, place: SlashTrigger.Place = .wholeDraft,
                     skills: [InstalledSkill], hostVersion: String? = nil, plans: Bool = false) -> [SlashCommand] {
        guard let bot else { return [] }
        let owners = bot.isGroup ? members : [bot]
        let own = skills.filter { skill in owners.contains { $0.skills.contains(skill.id) } }.map {
            SlashCommand(name: $0.id, icon: "book.pages", title: $0.name, detail: $0.description, warning: false, action: .skill($0.id))
        }
        let matches = { (command: SlashCommand) in
            query.isEmpty || command.name.localizedCaseInsensitiveContains(query) || command.title.localizedCaseInsensitiveContains(query)
        }
        let agent = (bot.isGroup ? [] : bot.agentCommands.map {
            SlashCommand(name: $0.name, icon: $0.skill ? "book.pages" : "", title: $0.name,
                         detail: $0.description.isEmpty ? $0.hint ?? "" : $0.description,
                         warning: false, action: .agent(name: $0.name, agent: bot.runningAgent, skill: $0.skill))
        }).filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
        if place == .midText {
            return readsMidText(hostVersion) ? own.filter(matches) + agent.filter(\.isSkill) : []
        }
        return (builtIn(bot, members: members, hostVersion: hostVersion, plans: plans) + own).filter(matches) + agent
    }

    /// The list in runs by where each command comes from: Codync (`agent` nil), or the agent that lists it.
    static func groups(_ commands: [SlashCommand]) -> [(agent: String?, commands: [SlashCommand])] {
        commands.reduce(into: []) { groups, command in
            let agent: String? = if case .agent(_, let agent, _) = command.action { agent } else { nil }
            if groups.last?.agent == agent, !groups.isEmpty {
                groups[groups.count - 1].commands.append(command)
            } else {
                groups.append((agent, [command]))
            }
        }
    }

    /// A draft that is just a built-in command (`/fast`): sending it runs the command.
    static func builtIn(for bot: Bot?, members: [Bot] = [], draft: String, hostVersion: String? = nil, plans: Bool = false) -> SlashCommand? {
        guard let bot, let name = query(draft.trimmingCharacters(in: .whitespacesAndNewlines)) else { return nil }
        return builtIn(bot, members: members, hostVersion: hostVersion, plans: plans).first { $0.name == name }
    }

    /// `/<id> rest` (or just `/<id>`) for one of the skills in `commands`: drawn as one chip leading a sent bubble,
    /// while the text itself stays as typed.
    static func chip(_ text: String, commands: [SlashCommand]) -> (command: SlashCommand, rest: String)? {
        guard text.hasPrefix("/") else { return nil }
        let body = text.dropFirst()
        let name = body.prefix { !$0.isWhitespace }
        let after = body[name.endIndex...]
        guard !name.isEmpty, after.isEmpty || after.hasPrefix(" "),
              let command = commands.first(where: { $0.name == name && $0.isSkill }) else { return nil }
        return (command, String(after.dropFirst()))
    }

    /// Backspace at the end of a skill word drawn as a chip (`skillWords`) takes the whole word, as the desktop's chip
    /// goes: `new` is `old` less that word's last character. The text without the word, and where the caret goes (in
    /// characters).
    static func wholeSkillDeleted(old: String, new: String, skills: ChipSkills, later: Bool) -> (text: String, caret: Int)? {
        let before = Array(old), after = Array(new)
        guard after.count == before.count - 1 else { return nil }
        let cut = zip(before, after).enumerated().first { $1.0 != $1.1 }?.offset ?? after.count
        guard Array(before[..<cut] + before[(cut + 1)...]) == after,
              let word = skillWords(old, skills: skills, later: later).first(where: { $0.upperBound - 1 == cut }) else { return nil }
        return (String(before[..<word.lowerBound] + before[word.upperBound...]), word.lowerBound)
    }

    /// The skills among `commands`: what a chip may stand for.
    static func skills(in commands: [SlashCommand]) -> ChipSkills {
        commands.filter(\.isSkill).reduce(into: ChipSkills(codync: [])) { skills, command in
            if command.isCodyncSkill { skills.codync.insert(command.name) } else { skills.agent.insert(command.name) }
        }
    }

    /// The `/<id>` words of `text` naming one of `skills`, as character offsets (the desktop's `draftPieces`, the host's
    /// `asked_ids`): each starts the text or follows whitespace and runs to the next whitespace. None when the text starts
    /// with a `/name` that is no skill (the agent's own command); one of the agent's own skills leading it is the only one
    /// (the agent runs it as typed, so nothing later asks); with `later` false only a leading one.
    static func skillWords(_ text: String, skills: ChipSkills, later: Bool) -> [Range<Int>] {
        let chars = Array(text)
        var words: [Range<Int>] = [], start = 0
        for (i, c) in (chars + [" "]).enumerated() where c.isWhitespace {
            let word = String(chars[start..<i])
            if word.hasPrefix("/") {
                let id = String(word.dropFirst())
                if start == 0 {
                    // The agent's own skill leading it goes to the agent as typed: a chip, and nothing after it asks.
                    if skills.agent.contains(id), !skills.codync.contains(id) { return [start..<i] }
                    guard skills.codync.contains(id) else { return [] }
                    words.append(start..<i)
                } else if later, skills.contains(id) {
                    words.append(start..<i)
                }
            }
            start = i + 1
        }
        return words
    }

    /// Every command that can start a message to `botId` (its chat's `/` list, unfiltered): what a chip may stand for.
    @MainActor static func all(for botId: String, in model: BotStore) -> [SlashCommand] {
        let bot = model.bots[botId]
        return list(for: bot, members: bot.map(model.members(of:)) ?? [], query: "", skills: model.installedSkills,
                    hostVersion: model.hostVersion?.version, plans: model.startsPlans)
    }

    /// The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's.
    static let sideHost = "2.55.0"

    /// The first host that reads a `/<skill id>` later in a message too; an older one reads only one starting it.
    static let midTextSkillHost = "2.57.1"

    /// The first host that draws `/new`'s *New session* divider; with an older one only the bot menu's confirmed New
    /// session shows, since nothing in the chat would show `/new` ran.
    static let newSessionHost = "2.57.3"

    /// Whether the computer's host reads a skill later in a message (one whose version isn't known yet counts as new).
    static func readsMidText(_ hostVersion: String?) -> Bool {
        !(hostVersion.map { AppVersion.isBelow($0, midTextSkillHost) } ?? false)
    }

    /// Fast mode, while the bot (or a member of the group) shows it; in a bot's own chat, then a side question, a new
    /// session and, on a computer that has them (`plans`), a plan thread.
    private static func builtIn(_ bot: Bot, members: [Bot], hostVersion: String?, plans: Bool) -> [SlashCommand] {
        if bot.isGroup {
            let group = GroupFastMode(members)
            return group.members.isEmpty ? [] : [fast(group.detail, group.state)]
        }
        let own = bot.fastModeShown ? [fast(bot.fastModeDetail, bot.fastModeState)] : []
        // A host command: one read-only question from the chat so far; a group has no single chat to ask about.
        let side = hostVersion.map({ !AppVersion.isBelow($0, sideHost) }) ?? true
            ? [SlashCommand(name: "side", icon: "questionmark.circle", title: "Side question",
                            detail: "Ask one question about the chat so far, without tools or a new turn (Claude Code bots)",
                            warning: false, action: .side)]
            : []
        // The bot menu's New session, typed: no confirm, typing it is the ask.
        let newSession = hostVersion.map({ !AppVersion.isBelow($0, newSessionHost) }) ?? true
            ? [SlashCommand(name: "new", icon: "arrow.counterclockwise", title: "New session",
                            detail: "Start over with a fresh context; the messages above stay in the chat",
                            warning: false, action: .newSession)]
            : []
        // A host command too: a thread that plans with the user, read only, before any work starts.
        return own + side + newSession + (plans ? [plan] : [])
    }

    /// `/plan <topic>`: a plan thread on the topic, opened with the chat's last messages.
    static let plan = SlashCommand(name: "plan", icon: "list.bullet.clipboard", title: "Plan",
                                   detail: "Plan it in a read-only thread before any work starts",
                                   warning: false, action: .plan)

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
