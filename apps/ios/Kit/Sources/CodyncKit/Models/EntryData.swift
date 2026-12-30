import Foundation

public struct EntryData: Codable, Hashable, Sendable {
    public var connectionRequest: ConnectionRequest?
    /// A memory line an older host put in the chat. Memory lives in the bot's memory settings, so it isn't shown.
    public var memory: MemoryLine?
    public var memoryFile: MemoryLine?
    /// notice: the agent summarized its context.
    public var compaction: Compaction?
    /// notice: the bot's chat starts over with this handoff.
    public var handoff: HandoffCard?
    public var routineId: String?
    public var runId: String?
    /// notice: a failed routine run the user can run again (`retryRoutineRun`).
    public var retry: Bool?
    /// notice: the bot moved to another agent of its chain, or back to its own.
    public var agentSwitch: AgentSwitch?
    /// notice: every agent of the chain was out of usage, so the message goes out again on its own when a limit resets.
    public var resend: Resend?
    /// notice: a model reached its own limit, and another model of the same login carries on.
    public var modelFallback: ModelFallback?
    /// notice (error): the bot has no fallbacks and its agent ran out of usage or was rate limited: offer to add one.
    public var addFallback: Bool?
    /// notice (error): the bot's sandbox kept the turn from starting, which its Sandbox settings fix.
    public var sandboxSettings: Bool?
    /// notice: the user started a new session here (the bot's menu or `/new`): a divider, nothing above it reaches the agent.
    public var newSession: Bool?
    /// notice: a bot chain paused near its usage limit; Continue (`continueChain`) lets it go on, once.
    public var continueChain: Bool?
    /// notice (info): offers the bot's chat this project's agent settings (`setProjectSettings`).
    public var projectSettings: String?
    /// The offer's answer: `on` or `off`; then it shows no actions.
    public var projectSettingsAnswer: String?
    public var text: String?
    public var final: Bool?
    /// user: queued | sent | cancelled | failed, and before the computer has it: sending | waiting (in the relay) | held (on this phone) | delivering · tool: pending | in_progress | completed | failed · permission: pending | answered | cancelled | expired
    public var status: String?
    /// user: taken back while it waited (`unqueue`), so it never went out. notice: a capsule that moved on from here. No
    /// view reads either (`Entry.isShown`).
    public var removed: Bool?
    /// user, agent: the computer that has the group and has yet to get this message; `failed` with `error` once it refused
    /// it (`Entry.isUndelivered`).
    public var waitsFor: String?
    /// user, in a group: the other computer it was written on.
    public var fromComputer: String?
    /// user: a queued message Send now handed to the agent, which hasn't said yet whether it takes it: its buttons wait.
    public var steering: Bool?
    public var clientNonce: String?
    public var title: String?
    public var toolKind: String?
    /// tool and permission: the call in words, for one of an MCP server's tools (host 2.58.3+); nil for a command or a
    /// file, which keep `title` (docs/features/chat-messages.md, "Tool calls").
    public var tool: ToolLabel?
    /// tool and permission: the call's arguments, secrets hidden and long values cut by the host.
    public var input: JSONValue?
    /// permission: the whole arguments, without what the card's command and changes already say (host 2.65.0+).
    public var arguments: JSONValue?
    /// permission: what the host says about the request, a line each, in English for the app to translate: that the
    /// agent didn't say which action of its script asks (host 2.66.0+).
    public var note: String?
    /// tool: whether it's the bot's own bookkeeping (composing its message, keeping its memory), left out of the
    /// working steps; `nil` from a host older than 2.25.0.
    public var bookkeeping: Bool?
    /// tool: the agent's id for the call.
    public var toolCallId: String?
    /// permission: what the request did, on the one line its answered card folds to; nil where `tool` says it, or the
    /// title does.
    public var summary: RequestSummary?
    /// permission: the call it allowed failed, and the end of what that call returned.
    public var failed: Bool?
    public var error: String?
    /// tool: the call that launched the subagent making this one (Claude Code only).
    public var parent: String?
    /// tool: what a subagent's launch says about it (Claude Code only).
    public var subagent: Subagent?
    public var output: String?
    public var diffs: [FileDiff]?
    public var locations: [Location]?
    public var options: [PermissionOption]?
    /// permission: the bot's sandbox asks whether it may connect to a domain that isn't on its allowlist.
    public var network: NetworkRequest?
    /// Additive notice card (its `status` is a `DecisionStatus`). Permission options retain their existing object format.
    public var decision: Bool?
    public var question: String?
    public var choices: [String]?
    public var recommended: Int?
    /// decision: `false` when only an option answers it (an agent's own question); missing: own words answer it too.
    public var ownWords: Bool?
    /// decision: a bot's side put it up in a conversation. In the bot's own chat it is the copy of that card.
    public var page: CardPage?
    /// decision: the computer asks it itself (a plan's card): its choices, and its question up to the first blank line, are
    /// Codync's words, not a bot's. user: the computer wrote its text (a connection's setup is done).
    public var ours: Bool?
    public var selected: String?
    /// decision: answered, but the agent hasn't read the answer yet: why (the host's word for it; the card only says
    /// that it waits).
    public var answerWaits: String?
    /// decision: the bot's chat answered a thread's card for the user, on their word in their message `message`.
    public var forUser: ForUser?
    /// permission, decision: the last host's card, expired as the host restarted, whose request the agent sent again
    /// to the next one: its new card is below.
    public var askedAgain: Bool?
    /// permission: the kind of Codync's own action an approval card asks about (`remoteGrant`: another computer's bot
    /// asks to use this one; `groupJoin`: another computer's group asks for a bot here); nil for an agent's request, and
    /// from a host that doesn't say.
    public var actionKind: String?
    public var command: String?
    public var detail: String?
    public var cwd: String?
    public var entries: [PlanItem]?
    /// notice: info | error
    public var style: String?
    /// notice, and what the host put in a thread: a round of a conversation, or work handed out (`Entry.conversationLink`).
    public var conversation: ConversationLink?
    /// The entry of its page a capsule opens at: its round's divider.
    public var conversationAnchor: String?
    /// agent in a group or a conversation: whom it asks there, each with how it stands.
    public var request: AskRequest?
    /// agent in a group: written in the bot's own chat, not in a turn there.
    public var fromChat: Bool?
    /// notice in a conversation: where a round of it begins.
    public var round: RoundInfo?
    /// notice in a conversation: what a side of it handed on.
    public var conclusion: Conclusion?
    public var heading: String?
    /// The bot that wrote it (a group shows who spoke).
    public var author: String?
    /// user: the message it replies to, as the computer quoted it.
    public var replyTo: ReplyQuote?
    /// The user's emoji reactions, oldest first.
    public var reactions: [String]?
    /// The bots' reactions, one per bot, oldest first.
    public var botReactions: [BotReaction]?
    /// Files sent with a user message.
    public var attachments: [Attachment]?
    /// Immutable files explicitly sent by the bot.
    public var files: [SharedFile]?
    /// agent: the message is a voice note, played inside its bubble above the text.
    public var voiceNote: Bool?
    /// notice: a finished voice call's length.
    public var callSeconds: Int?
    /// The voice call it was said in (user), answered during (agent), or that it ends (notice); the chat shows those
    /// messages only in the call's conversation.
    public var call: String?
    /// What the user pasted rather than typed, which memory never takes as their own words: kept for a resend.
    public var pasted: [String]?
    /// user: `voice` when a call's voice model wrote it for the user (`send_to_bot`).
    public var from: String?
    /// user, in a thread: the thread that sent it.
    public var fromThread: ThreadSender?
    /// user, in a thread: the chat passed it on, or an answer to what the thread asked came back.
    public var relay: Bool?
    /// user, in a thread: the level the turn that read it was lowered to (`ask`, `auto`); nil when it wasn't.
    public var held: String?
    /// agent in a conversation: long enough to fold.
    public var foldable: Bool?
    /// notice: what was said on a realtime call, oldest first.
    public var transcript: [CallLine]?
    /// agent: an artifact card, the bot's artifact as published then (the newest version shows).
    public var artifact: ArtifactRef?
    /// A card or message a thread put in its bot's chat: the thread (`WorkTask.swift`), with the title of its task.
    public var thread: ThreadRef?
    /// The task that thread works on.
    public var task: TaskRef?
    /// user: the outside app that wrote it over MCP (host `work::external`).
    public var mcp: MCPSender?
    /// notice in a manager's chat (`Created bot …`): the new bot, whose chat a tap opens (host 2.66.2+).
    public var createdBotId: String?
    /// notice in a bot's chat (`Planning · …`, `Working from plan · …`): the plan thread a tap opens, by its task id.
    public var planThread: ThreadRef?
    /// user: the first message of a plan thread opened from the chat, with the chat's last messages it opened with
    /// (plain text), folded above the topic as "From the chat".
    public var planContext: String?
    /// notice in a plan thread (`Plan saved · v3 · …`): the version a tap opens.
    public var planDoc: PlanVersion?
    /// notice in a plan thread (`Working · … started`): the working threads it started (task ids).
    public var planWork: [String]?
    /// agent in a group: the member's line about a task it started there (`GroupTask.swift`); `text` is its English.
    public var groupTask: GroupTask?

    /// Whether the user wrote it themselves, not the host (`from == "host"`) or an outside app: only in the user's own
    /// words does a skill later in the text count (host `market::Words`).
    public var userWrote: Bool { from != "host" && mcp == nil }

    public init(text: String? = nil, status: String? = nil, clientNonce: String? = nil) {
        self.text = text
        self.status = status
        self.clientNonce = clientNonce
    }
}

/// One line of a voice call: what the user said (`from: user`) or the voice answered (`voice`), with when (ms).
public struct CallLine: Codable, Hashable, Sendable {
    public var from: String
    public var text: String
    public var at: Int64?
    /// The app's id for the line: one sent again (its first answer lost) is kept once.
    public var id: String?

    public init(from: String, text: String, at: Int64?, id: String? = nil) {
        self.from = from
        self.text = text
        self.at = at
        self.id = id
    }
}

/// The message a reply quotes: its entry, who wrote it (`user` or a bot id) and its text (at most 500
/// characters, or its file names), and the artifact when it is an artifact card. A partial quote still decodes, so the
/// message itself always shows.
public struct ReplyQuote: Codable, Hashable, Sendable {
    public var id: String
    public var author: String
    public var text: String
    public var artifact: String?
    /// The reply answers the part of the message the user selected, which `text` then is.
    public var part: Bool?

    /// The selected part, as `send` takes it beside the message's id.
    public var selectedPart: String? { part == true ? text : nil }

    public init(id: String, author: String, text: String, artifact: String? = nil, part: Bool? = nil) {
        self.id = id
        self.author = author
        self.text = text
        self.artifact = artifact
        self.part = part
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? ""
        author = try c.decodeIfPresent(String.self, forKey: .author) ?? ""
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        artifact = try c.decodeIfPresent(String.self, forKey: .artifact)
        part = try c.decodeIfPresent(Bool.self, forKey: .part)
    }
}

/// What a request did (`summary` on a permission entry), as the host wrote it.
public struct RequestSummary: Codable, Hashable, Sendable {
    /// `note`: the agent's own words; `phrase`: a sentence of Codync's, translated through its `{token}` phrases;
    /// `code`: the command, shortened.
    public var kind: String
    public var text: String

    public init(kind: String, text: String) {
        self.kind = kind
        self.text = text
    }
}

/// A tool call in words (`tool` on a tool or permission entry): the host reads every way an agent names an MCP tool.
/// It decodes whatever a newer host sends: a missing field is empty, and `icon` stays a string.
public struct ToolLabel: Codable, Hashable, Sendable {
    /// The server as Codync names it (`chat`), or the outside one's.
    public var server: String
    public var name: String
    /// An English sentence the apps translate through their `{token}` phrases ("Add task: Fix login").
    public var title: String
    /// What its symbol stands for (`task`, `workflow`, `mcp`, …).
    public var icon: String
    /// An outside service's domain, for its logo.
    public var site: String?

    public init(server: String, name: String, title: String, icon: String, site: String? = nil) {
        self.server = server
        self.name = name
        self.title = title
        self.icon = icon
        self.site = site
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        server = (try? c.decodeIfPresent(String.self, forKey: .server)) ?? ""
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? ""
        title = (try? c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        icon = (try? c.decodeIfPresent(String.self, forKey: .icon)) ?? "mcp"
        site = try? c.decodeIfPresent(String.self, forKey: .site)
    }
}

public extension EntryData {
    /// The call's arguments as name and value rows, by name; nil when it kept none.
    var toolParams: [(name: String, value: String)]? {
        guard case let .object(map)? = arguments ?? input, !map.isEmpty else { return nil }
        return map.keys.sorted().map { ($0, map[$0]?.text ?? "") }
    }

    /// The other computer a remote tool's call ran on (`remote_read`, `remote_bash`, … take `computer`), shown beside
    /// the tool's name; nil for any other call.
    var remoteComputer: String? {
        guard tool?.server == "remote", case let .object(map)? = input, let name = map["computer"]?.string else { return nil }
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// An approval card asking for something that lasts between computers: another one's bot using this computer
    /// (`remoteGrant`), or a bot here taking part in another one's group (`groupJoin`).
    var isGrantRequest: Bool { actionKind == "remoteGrant" || isGroupJoin }
    var isGroupJoin: Bool { actionKind == "groupJoin" }
}

/// A memory line from an older host, known only to keep it out of the chat.
public struct MemoryLine: Codable, Hashable, Sendable {}

/// The outside app that wrote a message over MCP.
public struct MCPSender: Codable, Hashable, Sendable {
    public var label: String
}

/// One bot's emoji on a message.
public struct BotReaction: Codable, Hashable, Sendable {
    public var bot: String
    public var emoji: String
}

extension EntryData {
    /// The bots' reactions by emoji, in the order each first appeared.
    public var botReactionGroups: [(emoji: String, bots: [String])] {
        (botReactions ?? []).reduce(into: []) { groups, r in
            if let i = groups.firstIndex(where: { $0.emoji == r.emoji }) {
                groups[i].bots.append(r.bot)
            } else {
                groups.append((r.emoji, [r.bot]))
            }
        }
    }

    /// The sound a voice-note message plays inside its bubble: its first file, when the host marked the message
    /// and the chat can play it. A sound shared without the mark stays a file card.
    public var voiceNoteFile: SharedFile? {
        guard voiceNote == true, let file = files?.first, file.playsInChat else { return nil }
        return file
    }
}

/// A file sent with a message; the agent reads it on the computer.
public struct Attachment: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var size: Int64
    /// A picture's size in pixels as it shows; missing from other files, and from an older computer.
    public var width: Int?
    public var height: Int?

    public init(id: String, name: String, size: Int64, width: Int? = nil, height: Int? = nil) {
        self.id = id
        self.name = name
        self.size = size
        self.width = width
        self.height = height
    }

    /// A file on its way out, as the message shows it until the computer's copy comes.
    public init(_ file: OutgoingFile) {
        let pixels = Self.isImage(file.name) ? ImageData.size(of: file.data) : nil
        self.init(id: file.id.uuidString, name: file.name, size: file.byteCount,
                  width: pixels.map { Int($0.width) }, height: pixels.map { Int($0.height) })
    }

    public var isImage: Bool { Self.isImage(name) }

    public static func isImage(_ name: String) -> Bool {
        ["png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "bmp"].contains((name as NSString).pathExtension.lowercased())
    }

    public static func isAudio(_ name: String) -> Bool {
        ["mp3", "m4a", "wav", "aac"].contains((name as NSString).pathExtension.lowercased())
    }
}


/// Who answered a thread's choice card for the user (`forUser`): the user's message that gave the bot their answer.
public struct ForUser: Codable, Hashable, Sendable {
    public var message: String?
}

/// A choice card's (`request_decision`) lifecycle, as the host writes it in `status`.
public enum DecisionStatus: String, Sendable {
    case pending, answered, expired
}

public extension EntryData {
    /// A thread put it in the chat (a card, a file, a voice note, an artifact): its line names the thread's task,
    /// and typing in the chat doesn't answer it.
    var isFromThread: Bool { !(thread?.title.isEmpty ?? true) || !(task?.id.isEmpty ?? true) }

    /// A choice card takes the user's own words: not a thread's, nor one only an option answers.
    var takesOwnWords: Bool { !isFromThread && ownWords != false }

    /// A choice card's question: the computer's own part (`ours`) in the app's language, a bot's words as it wrote them.
    func decisionQuestion(_ tr: (String) -> String = { L10n.tr($0) }) -> String {
        let question = question ?? ""
        guard ours == true else { return question }
        let end = question.range(of: "\n\n")?.lowerBound ?? question.endIndex
        return tr(String(question[..<end])) + question[end...]
    }

    /// A message in the user's place as its bubble shows it: the computer's own sentence (`ours`) in the app's language,
    /// what someone wrote as it is.
    func sentText(_ tr: (String) -> String = { L10n.tr($0) }) -> String? { ours == true ? text.map(tr) : text }

    /// A choice as its card shows it.
    func decisionChoice(_ choice: String, _ tr: (String) -> String = { L10n.tr($0) }) -> String { ours == true ? tr(choice) : choice }

    /// What a decided choice card says: the option picked (marked when the bot answered it for the user), or that
    /// it went unanswered.
    var decisionOutcome: String {
        guard decisionStatus == .answered else {
            return askedAgain == true ? L10n.tr("Asked again below") : L10n.tr("No answer — the bot moved on")
        }
        let chosen = selected.map { decisionChoice($0) } ?? L10n.tr("Answered")
        return forUser == nil ? chosen : "\(chosen) · \(L10n.tr("Answered for you"))"
    }

    /// A choice card's status; nil for a value this app doesn't know.
    var decisionStatus: DecisionStatus? { status.flatMap(DecisionStatus.init(rawValue:)) }
}

/// The conversation a choice card is of: `name` is whom it is with, on the copy in the bot's own chat alone.
public struct CardPage: Codable, Hashable, Sendable {
    public var id: String
    public var name: String?
}

/// The thread that sent a message to another thread of its bot: its task's id and title.
public struct ThreadSender: Codable, Hashable, Sendable {
    public var taskId: String
    public var title: String
    /// The bot whose work the thread is, on a message in a conversation between bots.
    public var botId: String?
    /// `title` is the host's stand-in for one the reader may not see: it never shows.
    public var titleHidden: Bool?
    /// The outside app that started the thread.
    public var app: MCPSender?
}
