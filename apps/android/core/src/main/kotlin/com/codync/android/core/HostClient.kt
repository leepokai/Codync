package com.codync.android.core

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class Bot(
    val id: String,
    val name: String = "",
    val kind: String = "agent",
    val members: List<String> = emptyList(),
    /** A group's bots of other computers, beside [members]. */
    val remoteMembers: List<RemoteBot> = emptyList(),
    /** The computer that has this group, where that is another one: its name and members aren't changed here. */
    val ownedBy: GroupOwner? = null,
    /** Set on a conversation between bots or threads, a `group` the lists don't show; null for any other chat. */
    val conversation: BotConversation? = null,
    val description: String = "",
    val avatarColor: String = "blue",
    val avatarShape: String = "blob",
    val command: String? = null,
    /** The login profile it runs on ([LoginProfile]); null for the login the computer already has. */
    val loginProfile: String? = null,
    val cwd: String = "",
    val managedWorkspace: Boolean = false,
    /** The agent mode it works in ([AgentMode], its permissions); null for the agent's default. */
    val mode: String? = null,
    val model: String? = null,
    /** The model's own settings (effort, fast…): agent option id → value. */
    val modelOptions: Map<String, String> = emptyMap(),
    /** The agent's Fast mode: faster replies for more usage. */
    val fastMode: Boolean = false,
    /** `unknown` (no session yet), `offered`, `unsupported` or `refused` (`fastModeIssue` says why). */
    val fastModeSupport: String = "unknown",
    val fastModeIssue: String? = null,
    val notify: Boolean? = null,
    /** This bot's level on every device (a [NotificationLevel] wire name); null follows each device's own. */
    val notificationLevel: String? = null,
    val connectors: List<String> = emptyList(),
    val skills: List<String> = emptyList(),
    val computer: Boolean = false,
    /** The bot has a browser of its own on its computer (the built-in `browser` tools). */
    val browser: Boolean = false,
    /** The bot can create bots (which can too) and change any bot's setup (the built-in `manage` tools); null from an older host. */
    val manageTeam: Boolean? = null,
    /** The user's other computers list this bot and may message it; null from an older host. */
    val offeredToNetwork: Boolean? = null,
    /** The user's cloud assistant lists this bot and may message it; null from an older host. */
    val reachableByAssistants: Boolean? = null,
    /** The bot that created this one; null when the user did. */
    val createdBy: String? = null,
    /** Uses the memory all the user's bots share ("About you"); null from an older host. */
    val sharedMemory: Boolean? = null,
    /** Keeps the harness's own memory (Claude Code's…) on beside Codync's; null where it has no switch. */
    val harnessMemory: Boolean? = null,
    /** The harness keeps one memory for all its sessions that Codync can't turn off (Hermes Agent, Gemini CLI): every bot on it shares it. */
    val harnessMemoryShared: Boolean? = null,
    /** Codync's own memory is on; off only beside the harness's own ([harnessMemory]). Null from an older host. */
    val codyncMemory: Boolean? = null,
    /** The bot remembers things about the user as a person, not only the work; null from an older host. */
    val rememberPerson: Boolean? = null,
    /** The bot keeps what the user says about themselves, as its switch and its memories make it (iOS `rememberingPerson`). */
    val rememberingPerson: Boolean? = null,
    /** Dreaming's own agent, login and model; null: the bot's own agent, on the model [dreamModelRule] picks. */
    val dreamAgent: Fallback? = null,
    /** Which model of the bot's agent dreaming runs on (`same`, `cheapest`, `perAgent`); null from an older host. */
    val dreamModelRule: String? = null,
    /** The model dreaming runs on for each agent id under Per agent. */
    val dreamModels: Map<String, String>? = null,
    /** Quiet minutes before dreaming runs, and messages it reads a run; null is the host's default (20, 15). */
    val dreamIdleMinutes: Int? = null,
    val dreamBatch: Int? = null,
    /** When Codync summarizes its chat; null where it doesn't (an agent it can't ask to, a group, an older host). */
    val compaction: Compaction? = null,
    /** The sizes its agent's window allows; null until the agent has told its window. */
    val compactionTokens: CompactionTokens? = null,
    /** Where the agent compacts on its own by the user's settings (Claude Code's `autoCompactWindow`), shown beside Auto; null when unknown. */
    val agentCompactSize: Long? = null,
    /** Compact while idle, beside [compaction] (null exactly where that is); [idleCompactionFrom] `agent` where the user's
     *  own agent settings decide it ([CacheSetting]). */
    val idleCompaction: Boolean? = null,
    val idleCompactionFrom: String? = null,
    /** What Compact while idle runs: the agent's own compact command (`/compact`), or null where it has none and Codync
     *  starts a new session with a summary. */
    val idleCompactionVia: String? = null,
    /** The user's own time (minutes) and size (tokens) for Compact while idle; null: the recommended ones. */
    val idleCompactionAfter: Int? = null,
    val idleCompactionSize: Long? = null,
    /** What to show beside them; null where the bot has no such switch, or from a host without them: no rows to show. */
    val idleCompactionAdvice: IdleAdvice? = null,
    /** Keep the cache warm: the agent's own keep-warm pings, only for an agent that sends them; null while
     *  [cacheWarmingFrom] is `agent` when unknown. */
    val cacheWarming: Boolean? = null,
    val cacheWarmingFrom: String? = null,
    /** Moves whenever memory changes, so an open memory screen fetches it again. */
    val memoryRev: Long? = null,
    val autoName: Boolean = false,
    val createdAt: Long = 0,
    val startedAt: Long? = null,
    val workingChat: String? = null,
    val lastMessage: String? = null,
    /** The user wrote [lastMessage]: it begins with "You: ". False from an older host. */
    val lastMine: Boolean = false,
    val lastAt: Long = 0,
    @Serializable(with = BotStatusSerializer::class)
    val status: String = "idle",
    val activity: String = "",
    /** Who answers in the group or on the page now, and who comes after them; empty for a bot's own chat. */
    val answering: List<Answering> = emptyList(),
    val backend: String = "",
    val pinned: Boolean = false,
    /** The computer's lead bot: the host makes the first, and the user may pick another (`setLead`) or delete it. Placed in the roster like any bot, never hidden. */
    val lead: Boolean = false,
    /** The roster section the user put it in; null for none (or a host without sections). Kept while pinned or hidden. */
    val section: String? = null,
    /** Where the user dragged it in the roster, synced by the host to every device. */
    val position: Int = 0,
    val hidden: Boolean = false,
    /** The computer's box of threads started without a bot (desktop "No bot"): hidden, never a row in the roster. */
    val plain: Boolean = false,
    val unread: Int = 0,
    /** How many of [unread] are cards waiting on the user: the badge turns amber. 0 from an older host. */
    val waiting: Int = 0,
    /** Its chat's dot as the host sends it (a [NotificationDot] wire name); read through [dot]. */
    @SerialName("dot") val hostDot: String? = null,
    val rev: Long = 0,
    val deleted: Boolean = false,
    /** Agents that carry on, in order, when its own can't answer (out of usage, rate limited, signed out…); null from an older host. */
    val fallbacks: List<Fallback>? = null,
    /** The bot may set its own fallbacks, for example when the user asks it to; null from an older host. */
    val selfFallbacks: Boolean? = null,
    /** Thread settings: the agent its threads run on; null when they run on the bot's own. */
    val threadAgent: Fallback? = null,
    /** With Thread settings on, the threads' fallbacks; null from an older host (no Thread settings there). */
    val threadFallbacks: List<Fallback>? = null,
    /** With Thread settings on, the threads' permissions (a mode id), Fast mode and summarizing; each null: the chat's
     *  (Fast mode only on the chat's agent). */
    val threadMode: String? = null,
    val threadFastMode: Boolean? = null,
    val threadCompaction: Compaction? = null,
    val runningMode: String? = null,
    /** The running turn works in [runningMode] while the picked [mode] waits for the next one. */
    val modeWaits: ModeWaits? = null,
    /** The fallback it runs on right now; null on its own agent. */
    val agentStep: AgentStep? = null,
    /** Agents of its chain resting now. */
    val resting: List<Resting> = emptyList(),
    /** The `/` commands of the agent it runs on now. Empty from an older host, and for a group. */
    val agentCommands: List<AgentCommand> = emptyList(),
    /** Why side questions (`/side`) don't run for it on this computer (no OS sandbox holds its agent); null where they do. */
    val sideUnavailable: String? = null,
    /** What it keeps running on the computer. Empty from an older host, and for a group. */
    val devServers: List<DevServer> = emptyList(),
    /** Its box ([WorkTask]): every live or waiting task in dispatch order, then the ones ended in the last day. Empty from a host before the box, and for a group. */
    @Serializable(with = WorkSerializer::class)
    val work: List<WorkTask> = emptyList(),
    /** The most threads it runs at once; null from a host before the box. */
    // Unlimited goes as null; none is left out, so the mirror's copy reads back as it was.
    @EncodeDefault(EncodeDefault.Mode.NEVER)
    @Serializable(with = MaxThreadsSerializer::class)
    val maxThreads: Int? = null,
    /** Its group chats that work now (or wait on the user in their group), oldest first: threads outside its box
     *  and its seats. Empty from a host before them. */
    @Serializable(with = GroupChatsSerializer::class)
    val groupChats: List<GroupChat> = emptyList(),
    /** A thread that starts while another of its threads works in the same repository gets a git worktree of its own; null from an older host. */
    val threadWorktrees: Boolean? = null,
    /** Usage limits, the bot's usage brakes (off by default). Past [slowNearLimitPercent] of its agent's usage limit it runs
     *  one thread at a time; off, up to [maxThreads]. Null from an older host: no setting to show. */
    val slowNearLimit: Boolean? = null,
    val slowNearLimitPercent: Int? = null,
    /** Past [pauseNearLimitPercent] of an agent's usage limit, work bots hand each other without the user pauses for a
     *  Continue. Null from an older host: no setting to show. */
    val pauseNearLimit: Boolean? = null,
    val pauseNearLimitPercent: Int? = null,
    /** The agent's own messaging between sessions of the computer, allowed in Limits (off by default). Null for an agent
     *  with none Codync can close, or an older host: no switch to show. */
    val agentMessaging: Boolean? = null,
    val harnessMcp: Boolean? = null,
    /** Its limits on runaway work, by key (`limits`, each off by default; a group's on its room turns). Null from an older
     *  host: none to show. Keys this app doesn't know are kept and never shown. */
    val limits: Map<String, Limit>? = null,
    /** Its folder is in a git repository: where [threadWorktrees] matters. */
    val gitRepo: Boolean = false,
    /** The user's folders it sends work to, the first its default; empty from a host before projects (`hello.projects`). */
    val projects: List<String> = emptyList(),
    /** Whether each of [projects], in the same order, is in a git repository: where [worktreeMode] matters. */
    val projectGitRepos: List<Boolean> = emptyList(),
    /** Per project (a path in [projects]): the folders, relative to it, linked into each new worktree of it; null from a
     *  host before `hello.worktreeFill`. */
    val sharedFolders: Map<String, List<String>>? = null,
    /** Where its threads work ([WorktreeMode], by its wire name); null from a host before projects. */
    val worktreeMode: String? = null,
    /** Git is on the computer; null from an older host, which is counted as having it ([gitState]). */
    val gitInstalled: Boolean? = null,
    /** Why its chat opens no plan thread here (the OS sandbox can't hold its agent there): its Plan items show it instead.
     *  Null where plans open, and from an older host. */
    @Serializable(with = PlanUnavailableSerializer::class)
    val planUnavailable: PlanUnavailable? = null,
    /** How it stands outside its chat ([Outside]); null from an older host. */
    @Serializable(with = OutsideSerializer::class)
    val outside: Outside? = null,
    val customIcon: CustomIcon? = null,
    /** Its default project's agent settings and whether its chat uses them; null without any, and from an older host. */
    val projectSettings: ProjectSettings? = null,
    /** What its Sandbox section shows; null for a group, and from an older host. */
    @Serializable(with = BotSandboxSerializer::class)
    val sandbox: BotSandbox? = null,
) {
    /** Whether its saved project [path] is in a git repository; false for one it hasn't saved yet. */
    fun isGitProject(path: String): Boolean = projects.zip(projectGitRepos).any { (project, git) -> project == path && git }

    /** [rememberingPerson], or the switch from an older host that doesn't say. */
    val remembersPerson: Boolean get() = rememberingPerson ?: rememberPerson ?: true

    /** The messages in the badge the user hasn't read: what `markRead` clears (waiting cards stay counted). */
    val unseen: Int get() = unread - waiting

    /** Its chat's dot in the roster: amber while a card waits, else white while something is unread. A host before
     *  dots doesn't say (nor does one with none to show: the rule is the same), so it's worked out from [unread] and
     *  [waiting]; one this app doesn't know shows none. */
    val dot: NotificationDot? get() = if (hostDot == null) NotificationDot.ofChat(unread, waiting) else NotificationDot.of(hostDot)

    /** Its band in the roster: pinned bots, then the rest. Reordering stays inside a band. */
    val band: Int get() = if (pinned) 0 else 1

    /** An agent bot unless its agent said it has no Fast mode, or one that has it on (so it can be turned off). */
    val fastModeShown: Boolean get() = kind != "group" && (fastMode || fastModeSupport != "unsupported")

    /** Why Fast mode isn't in effect, when the agent turned it off itself, looked up with [tr]. */
    fun fastModeRefusal(tr: (String) -> String): String? = if (fastMode && fastModeSupport == "refused")
        tr(fill("The agent turned it off: {reason}. Switch it off and on to try again.", "reason" to (fastModeIssue ?: "not available"))) else null

    /** The bots that take part in a group, in member order, from [bots]; those of other computers last. */
    fun memberBots(bots: List<Bot>): List<Bot> =
        members.mapNotNull { id -> bots.firstOrNull { it.id == id } } + remoteMembers.filter { it.state == "allowed" }.map { it.face }

    /** Its status outside its chat: the chat's own from a host that names none. */
    val outsideStatus: String get() = outside?.status ?: status
    /** When what it does outside its chat started. */
    val outsideStartedAt: Long? get() = if (outside != null) outside.startedAt else startedAt

    /** Working anywhere: its own chat, a room or a routine. */
    val isWorking: Boolean get() = status in listOf("working", "needsYou")
    /** Working right now in this chat (its own, or a group it's in). */
    fun isWorking(chat: String): Boolean = isWorking && (workingChat ?: id) == chat
}

object HostClient {
    private val json = Json { ignoreUnknownKeys = true }

    suspend fun hello(channel: EncryptedChannel, computer: Computer): Computer =
        updatedComputer(channel.call("hello").jsonObject, computer)

    fun updatedComputer(hello: JsonObject, computer: Computer): Computer {
        require(hello.text("computerId") == computer.id && hello.text("signKey") == computer.signKey) {
            "This computer's identity changed. Pair it again."
        }
        val updated = computer.copy(
            name = hello.text("name")?.takeIf(String::isNotBlank) ?: computer.name,
            boxKey = hello.text("boxKey") ?: computer.boxKey,
            urls = hello["urls"]?.jsonArray?.map { it.jsonPrimitive.content }?.let(::directUrls) ?: computer.urls,
            cloud = hello.text("cloud"),
        )
        updated.validate()
        return updated
    }

    suspend fun bots(channel: EncryptedChannel): List<Bot> {
        // The host exposes its roster through revision-ordered events, like iOS.
        // This finite read never advances the caller's durable mirror cursor.
        return rosterSnapshot(channel.events(0))
    }

    fun decodeBot(event: JsonObject): Bot? {
        if (event.text("type") != "bot") return null
        return decode(event.getValue("bot").jsonObject)
    }

    fun decode(value: JsonObject): Bot {
        val bot = json.decodeFromJsonElement<Bot>(value)
        require(bot.id.isNotBlank() && bot.rev >= 0 && (bot.deleted || bot.name.isNotBlank())) { "The computer sent an invalid bot update." }
        return bot
    }
}
