package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlin.math.roundToInt

// The event box: what a bot works on away from its chat is a task in its box, and a bounded number of its threads
// take tasks from it. A thread is where a task is worked, with its own session (`WorkThreads.kt` reads its transcript).

/** The six words for work, the same on the wire and in every client. */
@Serializable
enum class WorkStatus(val title: String) {
    @SerialName("waiting") Waiting("Waiting"), @SerialName("working") Working("Working"), @SerialName("needsYou") NeedsYou("Needs you"),
    @SerialName("done") Done("Done"), @SerialName("failed") Failed("Failed"), @SerialName("stopped") Stopped("Stopped");

    /** A thread has it: working, or waiting on the user's approval. */
    val live: Boolean get() = this == Working || this == NeedsYou
    val ended: Boolean get() = this == Done || this == Failed || this == Stopped
    /** Still in the bot's hands: a thread has it, or it waits for one. */
    val open: Boolean get() = live || this == Waiting
}

@Serializable
enum class WaitKind {
    @SerialName("next") Next, @SerialName("behind") Behind, @SerialName("after") After, @SerialName("usage") Usage,
    @SerialName("limitReset") LimitReset,
}

/** Why a task waits: a thread to come free, tasks ahead of it ([ahead]), the task it follows, the usage limit of the
 *  [agent] it names (null from an older host), or every agent of its chain resting until [at] (ms), when its messages go
 *  out again. */
@Serializable
data class WorkWait(val kind: WaitKind, val ahead: Int = 1, val agent: String? = null, val at: Long? = null)

/**
 * How a thread is approved: the [mode] it works in on the agent it runs on (its bot's threads', or that agent's stand-in
 * for it; null: the agent's default), and whether it keeps any of its permissions, Fast mode or summarizing of its own
 * ([own]: started with them, or picked in its model panel) rather than its bot's threads'. [waits]: its running turn works
 * in [mode] while another one, picked since, waits for the next.
 */
@Serializable
data class ThreadPermissions(val mode: String? = null, val own: Boolean = false, val waits: ModeWaits? = null) {
    /** The mode picked for it: the one that waits, else the one it works in. */
    val picked: String? get() = if (waits != null) waits.next else mode
}

/**
 * The fallback step a thread runs on (its row's `fallback`, only while on one): the step, its agent, login and model, the
 * login it fell back from ([head]) and how that rests ([headRest]); [headBack]: that login rests no more, so the thread's
 * next turn goes back to it.
 */
@Serializable
data class ThreadFallback(val step: Int = 0, val agent: String = "", val loginProfile: String? = null, val model: String? = null,
    val head: Head = Head(), val headRest: Rest? = null, val headBack: Boolean = false) {
    /** The login it fell back from, and its model (null from an older host). */
    @Serializable data class Head(val agent: String = "", val loginProfile: String? = null, val model: String? = null) {
        val login: Login get() = Login(agent, loginProfile)
    }
    @Serializable data class Rest(val until: Long = 0, val reason: String = "")

    val login: Login get() = Login(agent, loginProfile)
    /** [headRest] as a model menu's status row reads it. */
    val rest: HeadRest? get() = headRest?.let { HeadRest(it.until, it.reason) }
}

@Serializable
enum class SourceKind { @SerialName("routine") Routine, @SerialName("request") Request }

/** Where a task came from when the bot didn't add it itself: a run of the routine [id], or a request from the bot
 *  [id] (null when the asking bot isn't one of this computer's). */
@Serializable
data class WorkSource(val kind: SourceKind, val id: String? = null)

/** The outside app that started a thread over MCP (docs/features/mcp-access.md); only its name shows. */
@Serializable
data class StartedBy(val label: String = "")

/** The group chat a member bot started a task from (`add_task` in its reply there); only its [name] shows. */
@Serializable
data class FromGroup(val id: String = "", val name: String = "")

/** The git worktree a thread works in, when it started while another thread of the bot worked in the same repository. */
@Serializable
data class Worktree(val branch: String, val path: String = "")

/** A piece of work a thread's agent reports running in the background: a command, a workflow, a monitor. */
@Serializable data class BackgroundTask(
    val id: String,
    /** What the agent calls it: a workflow's name, a command's description. */
    val name: String,
    /** What it does now, when the agent says (a workflow's phase and agent). */
    val activity: String? = null,
    val startedAt: Long = 0,
)

/**
 * How full a thread's conversation is, as its agent last said (ACP `usage_update`; iOS `WorkTask.Context`): shown in its
 * Usage sheet, under the plan. The host sends only a reading with a window.
 */
@Serializable data class WorkContext(
    /** Tokens in the context. */
    val used: Long,
    /** The window's size. */
    val size: Long,
) {
    /** The share of the window in use, 0 to 100. */
    val percent: Int get() = (used * 100 / size.coerceAtLeast(1)).coerceIn(0, 100).toInt()

    /** `176k of 200k tokens`. */
    fun line(tr: (String) -> String): String = fill(tr("{used} of {size} tokens"), "used" to compactCount(used), "size" to compactCount(size))
}

/** A card a task waits on, and what it asks: one of an agent to sign in to, an approval's tool sentence (translated
 *  here) or the card's own words. */
@Serializable data class TaskCard(val id: String, val agent: String? = null, val tool: String? = null, val title: String? = null) {
    fun ask(tr: (String) -> String): String? = when {
        agent != null -> fill(tr("Needs {agent} sign-in"), "agent" to agent)
        tool != null -> tr(tool)
        else -> title?.takeIf { it.isNotEmpty() }
    }
}

/** One piece of work in a bot's box (`bot.work`). */
@Serializable
data class WorkTask(
    val id: String,
    val title: String = "",
    val status: WorkStatus,
    /** What its thread is doing now, in the host's words; empty until it says. */
    val activity: String = "",
    /** The thread that has or had it; null for one no thread has taken. */
    val thread: String? = null,
    val wait: WorkWait? = null,
    /** It gave way to another task once, and starts again from its brief. */
    val cutIn: Boolean = false,
    val createdAt: Long = 0,
    val startedAt: Long? = null,
    /** Since when it does what [activity] says (its turn's start, or its background work's), the working line's clock:
     * not [startedAt], which counts the task's whole time (#1592). Null while nothing runs, and from an older host. */
    val activeSince: Long? = null,
    val endedAt: Long? = null,
    /** What its thread reported, or why it failed. */
    val result: String = "",
    /** Null for one the bot added. */
    val source: WorkSource? = null,
    /** Null for a thread that works in the bot's own folder. */
    val worktree: Worktree? = null,
    /** It takes the user's messages ([canTalk]): the bot's own task whose thread still exists. False from an older host. */
    val talk: Boolean = false,
    /** Its thread takes files with the user's messages too. False from a host before them, where the box has no +. */
    val talkFiles: Boolean = false,
    /** Where its thread works (a worktree's folder for one in a worktree); null for one no thread has taken, and from an older host. */
    val folder: String? = null,
    /** [folder] is the one Codync made for a thread without a bot, which reads "Own folder". False from an older host. */
    val ownFolder: Boolean = false,
    /** How often something was said about it since it was handed out: its words ([TaskWords]) are read again as it grows. */
    val later: Int = 0,
    /** The agent its thread runs on (a backend id); null for the bot's own, and from an older host. */
    val agent: String? = null,
    /** It takes one of the bot's seats, as the host says (a thread the user started takes none); null from an older host ([takesSeat]). */
    val seat: Boolean? = null,
    /** The agent its thread runs on now, or ran on last (a backend id); null before a thread took it, and from an older host. */
    val runsOn: String? = null,
    /** The login profile of the fallback its thread runs on, from an older host, whose [loginProfile] left a fallback out
     *  (a newer one puts the step's login there); null otherwise. */
    val runsOnLogin: String? = null,
    /** The outside app that started it over MCP; null for the user's own, and from an older host. */
    val startedBy: StartedBy? = null,
    /** The group chat its bot started it from; null for any other, and from an older host. */
    val group: FromGroup? = null,
    /** The model its thread runs on with its settings, or the one it will start on (`setThreadModel` switches it); null from a host before `threadModel`. */
    val model: ThreadSetup.Model? = null,
    /** The login of the agent its thread runs on (a fallback's while on one); null for that agent's default login. */
    val loginProfile: String? = null,
    /** What its thread's agent runs in the background, oldest first: the task waits on it. Empty from an older host, and for an agent that doesn't say. */
    val background: List<BackgroundTask> = emptyList(),
    /** The pull request its thread is tied to, as its host last looked it up; null for none, and from an older host. */
    val pr: PullRequest? = null,
    /** How full its thread's conversation is; null until its agent says (and for an agent that never does), and from an older host. */
    val context: WorkContext? = null,
    /** How much of its plan the account its thread runs on has used: its header's ring ([PlanRing]); null without a
     *  reading of that plan, and from an older host. */
    val plan: PlanRing? = null,
    /** Who started it ([ThreadOrigin]); null from a host before dots, where no thread notifies. */
    val origin: ThreadOrigin? = null,
    /** Its thread runs on an agent, login or model the user picked for it, not its bot's: it can follow the bot again. */
    val pinned: Boolean = false,
    /** How its thread is approved, changed in its model panel (`setThreadOptions`); null from an older host. */
    val permissions: ThreadPermissions? = null,
    /** Its thread asks its agent for Fast mode; false from an older host. */
    val fastMode: Boolean = false,
    /** When its thread's conversation is summarized; null where Codync doesn't, and from an older host. */
    val compaction: Compaction? = null,
    /** The fallback step its thread runs on; null on its own (and from an older host). Its [runsOn], [model] and
     *  [loginProfile] are that step's then. */
    val fallback: ThreadFallback? = null,
    /** Its row's dot as the host says, which the tab and headings over it count; null for none, and always for a
     *  thread a bot started (the decoding drops one). */
    val dot: NotificationDot? = null,
    /** What its thread does while the task works, as its host decides ([ThreadPhase]); null otherwise, and from an older host. */
    val phase: ThreadPhase? = null,
    /** Whom its thread waits on while [phase] is [ThreadPhase.Awaiting]. */
    val awaiting: ThreadAwaiting? = null,
    /** Work, or a plan thread's plan ([TaskKind]); work from an older host. */
    val kind: TaskKind = TaskKind.Work,
    /** A plan's latest saved version; null before its first save, and for work. */
    val planDoc: PlanDoc? = null,
    /** A plan's working threads started from it (task ids), in the order they started. */
    val started: List<String> = emptyList(),
    /** The plan a working thread was started from; null for any other. */
    val fromPlan: FromPlan? = null,
    /** What holds a plan's agent read only, the host's word as sent ([planHoldExplanation] reads it); null for work. */
    val hold: String? = null,
    /** A plan's start card is open in its thread (its status then reads Needs you). */
    val startCard: Boolean = false,
    /** A plan whose turn ended with no work started from it yet: still open, never done (the host's `planOpen`). */
    val planOpen: Boolean = false,
    /** The card in its bot's chat it waits on, as its host says; null when none does, and from an older host. */
    val card: TaskCard? = null,
    /** The folder on another computer its thread works in ([WorkSerializer] reads it); null for one here. */
    val remote: RemoteFolder? = null,
) {
    /** The agent its thread runs on, or will: its own, else the one it was started on, else [bot]'s (none for the box of threads without a bot). */
    fun agentOf(bot: Bot): String? = runsOn ?: agent ?: bot.backend.takeUnless { bot.plain }

    /** The login profile its thread runs on now, whose plan its usage reads: the fallback's while on one, else its own. */
    val runningLogin: String? get() = runsOnLogin?.takeIf { it.isNotEmpty() } ?: loginProfile

    /** It takes one of the bot's seats (`maxThreads`): the host's word, else a live task. */
    val takesSeat: Boolean get() = seat ?: status.live

    /** The user may rename it: any thread but another bot's request, whose owner named it. A routine's run only where the
     *  host's routine runs take messages ([routineRunsTalk]): an older host refuses to rename one. */
    fun canRename(routineRunsTalk: Boolean): Boolean = when (source?.kind) {
        SourceKind.Routine -> routineRunsTalk
        SourceKind.Request -> false
        null -> true
    }

    /** It waits on a card in its bot's chat: it needs the user, but not only for a usage limit to reset, which has no card. */
    val asksInChat: Boolean get() = status == WorkStatus.NeedsYou && wait?.kind != WaitKind.LimitReset
}

/** The host holds the box to one thread at a time because its agent is near a usage limit: a task waits for that. */
fun heldByUsage(work: List<WorkTask>): Boolean = work.any { it.status == WorkStatus.Waiting && it.wait?.kind == WaitKind.Usage }

/** The one action a thread's header keeps a tap away beside its ⋯, by how it stands (iOS `ThreadMenu.quickAction`): Try
 *  again once it failed or was stopped. Stop is the composer's, and the rest wait in the menu. */
fun quickAction(task: WorkTask, work: List<WorkTask>, maxThreads: Int?): WorkAction? =
    WorkAction.Retry.takeIf { it in workActions(task, work, maxThreads) }

/** The most threads a bot may be set to run at once (the host's `MAX_THREADS`); a host before `hello.maxThreadsLimit` takes [OLD_MAX_THREADS]. */
const val MAX_THREADS = 99
const val OLD_MAX_THREADS = 6
/** The usage percents a usage brake may start at (the host's `BRAKE_PERCENTS`), in steps of [BRAKE_STEP]. */
val BRAKE_PERCENTS = 50..95
const val BRAKE_STEP = 5

/** How many a bot runs at once unless the user changed it: what a host that sends no `maxThreads` is counted as; also what Specific number starts at. */
const val DEFAULT_MAX_THREADS = 3

/** [Bot.maxThreads] for a bot with no ceiling: `null` on the wire (`hello.unlimitedThreads`), Unlimited in its settings. */
const val UNLIMITED_THREADS = 0

/**
 * A bot's `work`, read leniently: a list this app can't read is no tasks, a null field is a missing one, a reason to
 * wait it can't read is none, a source it doesn't know reads as the bot's own, a model it can't read is none, and a task it still can't read (no id, a status it doesn't know) is left out, never a lost bot.
 */
internal object WorkSerializer : KSerializer<List<WorkTask>> {
    private val list = ListSerializer(WorkTask.serializer())
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<WorkTask>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<WorkTask> {
        val json = decoder as? JsonDecoder ?: return list.deserialize(decoder)
        return (json.decodeJsonElement() as? JsonArray).orEmpty().mapNotNull { task ->
            val fields = task.present() ?: return@mapNotNull null
            val wait = fields["wait"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(WorkWait.serializer(), JsonObject(it)) }.getOrNull() }
            val source = fields["source"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(WorkSource.serializer(), JsonObject(it)) }.getOrNull() }
            val worktree = fields["worktree"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(Worktree.serializer(), JsonObject(it)) }.getOrNull() }
                ?.takeIf { it.branch.isNotEmpty() }
            val background = (fields["background"] as? JsonArray).orEmpty().mapNotNull { backgroundTask(it) }
            val model = ThreadSetup.Model.decode(fields["model"])
            // One without a name (or that doesn't read) says nothing rather than failing the row.
            val group = fields["group"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(FromGroup.serializer(), JsonObject(it)) }.getOrNull() }
                ?.takeIf { it.name.isNotEmpty() }
            val loginProfile = (fields["loginProfile"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
            val pr = pullRequest(fields["pr"])
            val context = fields["context"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(WorkContext.serializer(), JsonObject(it)) }.getOrNull() }
                ?.takeIf { it.size > 0 }
            // One this app can't read (a level a newer host adds) shows no ring rather than failing the row.
            val plan = fields["plan"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(PlanRing.serializer(), JsonObject(it)) }.getOrNull() }
            // One this app doesn't know (a newer host's) reads as none.
            val origin = ThreadOrigin.of((fields["origin"] as? JsonPrimitive)?.takeIf { it.isString }?.content)
            val dot = NotificationDot.of((fields["dot"] as? JsonPrimitive)?.takeIf { it.isString }?.content)
                ?.takeIf { origin == ThreadOrigin.User }
            // One this app can't read shows the thread as on its own agent rather than failing the row.
            val fallback = fields["fallback"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(ThreadFallback.serializer(), JsonObject(it)) }.getOrNull() }
                ?.takeIf { it.agent.isNotEmpty() }
            val pinned = (fields["pinned"] as? JsonPrimitive)?.booleanOrNull == true
            // One this app doesn't know (a newer host's) reads as none: the row says what it did before.
            val phase = ThreadPhase.of((fields["phase"] as? JsonPrimitive)?.takeIf { it.isString }?.content)
            val awaiting = ThreadAwaiting.of((fields["awaiting"] as? JsonPrimitive)?.takeIf { it.isString }?.content)
            // A plan's fields, each read on its own: one this app can't read is none, never a lost row.
            val kind = TaskKind.of((fields["kind"] as? JsonPrimitive)?.takeIf { it.isString }?.content)
            val started = (fields["started"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { id -> id.isString }?.content }
            val hold = (fields["hold"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            val startCard = (fields["startCard"] as? JsonPrimitive)?.booleanOrNull == true
            val planOpen = (fields["planOpen"] as? JsonPrimitive)?.booleanOrNull == true
            // Its footer's settings, each read on its own: one this app can't read is none.
            val fastMode = (fields["fastMode"] as? JsonPrimitive)?.booleanOrNull == true
            val compaction = fields["compaction"]?.takeUnless { it == JsonNull }
                ?.let { runCatching { json.json.decodeFromJsonElement(Compaction.serializer(), it) }.getOrNull() }
            val card = fields["card"]?.present()?.let { runCatching { json.json.decodeFromJsonElement(TaskCard.serializer(), JsonObject(it)) }.getOrNull() }
            // One this app can't read is a folder here.
            val remote = RemoteFolder.decode(fields["remote"])
            runCatching { json.json.decodeFromJsonElement(WorkTask.serializer(),
                JsonObject(fields - "wait" - "source" - "worktree" - "background" - "model" - "group" - "loginProfile" - "pr" - "origin" - "dot" - "context" - "plan"
                    - "fallback" - "pinned" - "phase" - "awaiting" - "fastMode" - "compaction" - "card" - "remote" - PLAN_FIELDS)) }.getOrNull()
                ?.takeIf { it.id.isNotEmpty() }
                ?.copy(wait = wait, source = source, worktree = worktree, background = background, model = model, group = group, loginProfile = loginProfile, pr = pr,
                    origin = origin, dot = dot, context = context, plan = plan, fallback = fallback, pinned = pinned, phase = phase,
                    awaiting = awaiting, kind = kind, planDoc = PlanDoc.decode(fields["planDoc"]), started = started,
                    fromPlan = FromPlan.decode(fields["fromPlan"]), hold = hold, startCard = startCard, planOpen = planOpen,
                    fastMode = fastMode, compaction = compaction, card = card, remote = remote)
        }
    }
}

/** A plan's row fields, which [WorkSerializer] reads leniently on their own. */
private val PLAN_FIELDS = setOf("kind", "planDoc", "started", "fromPlan", "hold", "startCard", "planOpen")

/** One of a task's `background` items; one without an id is unreadable. */
private fun backgroundTask(item: JsonElement): BackgroundTask? {
    val fields = item.present() ?: return null
    fun text(key: String) = (fields[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    val id = text("id")?.takeIf { it.isNotEmpty() } ?: return null
    val startedAt = (fields["startedAt"] as? JsonPrimitive)?.doubleOrNull?.toLong() ?: 0
    return BackgroundTask(id, text("name").orEmpty(), text("activity")?.takeIf { it.isNotEmpty() }, startedAt)
}

/** An object's fields that have a value: a null field is a missing one. */
private fun JsonElement.present(): Map<String, JsonElement>? = (this as? JsonObject)?.filterValues { it !is JsonNull }

/**
 * How a bot stands outside its chat (`bot.outside`): it needs the user while the chat or one of its tasks waits on
 * them, works while the chat works or its box holds anything that isn't over, else is as its chat. What keeps the
 * ongoing notification and the widgets going while tasks work after the chat's turn ended.
 */
@Serializable
data class Outside(@Serializable(with = BotStatusSerializer::class) val status: String, val startedAt: Long? = null)

/** A bot's status in today's words (idle, working, needsYou, failed): a host before 2.57.0 says `needsInput` and `error`. */
fun botStatus(raw: String): String = when (raw) { "needsInput" -> "needsYou"; "error" -> "failed"; else -> raw }

/** A bot's status read through [botStatus], wherever it comes from: the computer, or a row stored before 2.57.0. */
object BotStatusSerializer : KSerializer<String> {
    override val descriptor = String.serializer().descriptor
    override fun serialize(encoder: Encoder, value: String) = encoder.encodeString(value)
    override fun deserialize(decoder: Decoder): String = botStatus(decoder.decodeString())
}

/** A bot's `outside`, read leniently: one this app can't read is none (the chat's own status then), never a lost bot. */
internal object OutsideSerializer : KSerializer<Outside?> {
    private val outside = Outside.serializer().nullable
    override val descriptor = outside.descriptor
    override fun serialize(encoder: Encoder, value: Outside?) = outside.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): Outside? {
        val json = decoder as? JsonDecoder ?: return outside.deserialize(decoder)
        val fields = json.decodeJsonElement().present() ?: return null
        return runCatching { json.json.decodeFromJsonElement(Outside.serializer(), JsonObject(fields)) }.getOrNull()?.takeIf { it.status.isNotEmpty() }
    }
}

/** A bot's `maxThreads`, within 1 to [MAX_THREADS] or [UNLIMITED_THREADS] for `null`; null from a host before the box (no
 *  field, the property's default), or for a value this app can't read. */
internal object MaxThreadsSerializer : KSerializer<Int?> {
    private val number = Int.serializer().nullable
    override val descriptor = number.descriptor
    override fun serialize(encoder: Encoder, value: Int?) = number.serialize(encoder, value.takeIf { it != UNLIMITED_THREADS })
    override fun deserialize(decoder: Decoder): Int? {
        val json = decoder as? JsonDecoder ?: return number.deserialize(decoder)
        val element = json.decodeJsonElement()
        if (element is JsonNull) return UNLIMITED_THREADS
        val value = (element as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull ?: return null
        return value.roundToInt().coerceIn(1, MAX_THREADS)
    }
}

/** How the Threads list groups the threads that don't need the user (desktop `threadsGroup`), one at a time; [None] lists them all under Recent. */
enum class ThreadGrouping { None, Folder, Bot, Computer, Status }

/** What a Threads group gathers: a folder a thread works in outside its bot's own, a routine's runs, a bot, or a computer. */
enum class ThreadGroupKind { Folder, Routine, Bot, Computer }

/**
 * Group by status's groups (desktop `StatusGroup`), in the order they show: it needs the user, something unseen (a failed
 * turn too), working, waiting for a seat, then the rest (idle bots, done threads). The Threads list's Needs you is its own top section.
 */
enum class StatusGroup {
    NeedsYou, Unread, Working, Waiting, Rest;

    /** Its heading's phrase in the Bots list ([bots]) or the Threads list. */
    fun title(bots: Boolean): String = when (this) {
        NeedsYou -> "Needs you"
        Unread -> "Unread"
        Working -> "Working"
        Waiting -> "Waiting"
        Rest -> if (bots) "Idle" else "Done"
    }
}

/** A bot's place in Group by status (desktop `botStatusGroup`), the first that holds: it or one of its threads needs the
 *  user, its chat has something unseen, it works (its chat or its box), else idle. */
val Bot.statusGroup: StatusGroup get() = when {
    outsideStatus == "needsYou" || dot == NotificationDot.NeedsYou || work.any { it.status == WorkStatus.NeedsYou } -> StatusGroup.NeedsYou
    dot == NotificationDot.Unread || dot == NotificationDot.Failed -> StatusGroup.Unread
    outsideStatus == "working" || work.any { it.status.live } -> StatusGroup.Working
    else -> StatusGroup.Rest
}

/** A thread's place in Group by status below Needs you (desktop `threadStatusGroup`): a status that doesn't show counts as done. */
private fun ThreadRow<*>.statusGroup(): StatusGroup = when {
    task.dot == NotificationDot.Unread || task.dot == NotificationDot.Failed -> StatusGroup.Unread
    // An open plan waits for the user to start it: never done.
    task.planOpen -> StatusGroup.Waiting
    !shown -> StatusGroup.Rest
    task.status == WorkStatus.Working -> StatusGroup.Working
    task.status == WorkStatus.Waiting -> StatusGroup.Waiting
    else -> StatusGroup.Rest
}

/** One row of the Threads list; [id]: its bot and the task (task ids are only unique within a bot); [shown]: whether its status
 *  shows ([WorkTask.statusShown]). */
data class ThreadRow<T>(val of: T, val task: WorkTask, val id: String, val shown: Boolean)

/** Every task of [roster]'s bots as a row, each bot's in its own order. */
private fun <T> threadRows(roster: List<T>, bot: (T) -> Bot, keyOf: (T) -> String, botStatus: (T) -> Boolean): List<ThreadRow<T>> = roster.flatMap { of ->
    val key = keyOf(of)
    val shows = botStatus(of)
    bot(of).work.map { ThreadRow(of, it, "$key/${it.id}", it.statusShown(shows)) }
}

/** The one Threads group of every thread in a folder Codync made for it ([WorkTask.ownFolder]), titled "Own folder", a phrase the view looks up. */
const val OWN_FOLDER_GROUP = "folder:own"

/** The one Threads group, by bot, of every computer's threads without a bot ([Bot.plain]), titled "No bot", a phrase the view looks up. */
const val NO_BOT_GROUP = "bot:plain"

/** One group of the Threads list; [title] is the folder's last name, the routine's, the bot's or the computer's; [rows],
 *  its [plans], then its [threads]. */
data class ThreadGroup<T>(val key: String, val kind: ThreadGroupKind, val title: String, val rows: List<ThreadRow<T>>) {
    /** Shows [title] as it is: a bot's, a folder's, a routine's or a computer's own name, not one of our words. */
    val verbatim: Boolean get() = key != NO_BOT_GROUP && key != OWN_FOLDER_GROUP
    /** Its threads that aren't plans. */
    val threads: List<ThreadRow<T>> get() = rows.filter { it.task.kind != TaskKind.Plan }
    /** The key its Plans heading folds under, in the same set as its own. */
    val plansKey: String get() = "plans/$key"
    /** Its plan threads, which it lists first, apart above its other threads under a small Plans heading. */
    val plans: List<ThreadRow<T>> get() = rows.filter { it.task.kind == TaskKind.Plan }
}

/** The Threads list's parts; [byStatus], grouped by status: each [StatusGroup] below Needs you that has rows, in order. */
data class ThreadSections<T>(val needsYou: List<ThreadRow<T>>, val groups: List<ThreadGroup<T>>, val recent: List<ThreadRow<T>>,
    val byStatus: List<Pair<StatusGroup, List<ThreadRow<T>>>> = emptyList())

/** Where a task's thread works: on another computer `computer:/path`, else its folder, else its worktree's. */
val WorkTask.wherePath: String? get() = listOfNotNull(remote?.named, folder, worktree?.path).firstOrNull { it.isNotEmpty() }

/** When a thread last moved: it ended, else it started, else it was added. */
private val WorkTask.lastActive: Long get() = endedAt ?: startedAt ?: createdAt

/**
 * Every task of [roster]'s bots as the Threads list shows it (desktop `threadSections`), newest first (by last activity with
 * [byActivity], else by when it was added): what needs the user, then the groups [grouping]
 * makes (folder grouping also gathers routines' runs; a bot's and a computer's groups keep the roster's order, the others
 * come newest first; every computer's threads without a bot are one group; by status: [ThreadSections.byStatus]), then the rest. [keyOf] tells bots apart across computers; [computerOf] names a bot's computer.
 * [botStatus]: whether a bot's computer shows bot threads' status; one that doesn't show isn't under Needs you. A plan
 * thread lists where its group puts it; inside a group its plans come first, above its other threads ([ThreadGroup.plans]).
 */
fun <T> threadSections(roster: List<T>, bot: (T) -> Bot, keyOf: (T) -> String, computerOf: (T) -> String, grouping: ThreadGrouping,
    byActivity: Boolean = false, botStatus: (T) -> Boolean = { false }): ThreadSections<T> {
    val botKey = { of: T -> if (bot(of).plain) NO_BOT_GROUP else "bot:${keyOf(of)}" }
    val time: (WorkTask) -> Long = if (byActivity) { task -> task.lastActive } else { task -> task.createdAt }
    val order = compareByDescending<ThreadRow<T>> { time(it.task) }
    // A bot-started thread whose status doesn't show isn't under Needs you: its bot's chat carries its card.
    val (needsYou, rest) = threadRows(roster, bot, keyOf, botStatus).partition { it.task.status == WorkStatus.NeedsYou && it.shown }
    val groups = linkedMapOf<String, ThreadGroup<T>>()
    val recent = mutableListOf<ThreadRow<T>>()
    if (grouping == ThreadGrouping.Status) {
        val byStatus = rest.sortedWith(order).groupBy { it.statusGroup() }
        return ThreadSections(needsYou.sortedWith(order), emptyList(), recent, StatusGroup.entries.mapNotNull { group -> byStatus[group]?.let { group to it } })
    }
    for (row in rest.sortedWith(order)) {
        val (of, task) = row
        val path = task.wherePath
        val source = task.source
        val group: ThreadGroup<T>? = when {
            grouping == ThreadGrouping.Bot -> ThreadGroup(botKey(of), ThreadGroupKind.Bot, if (bot(of).plain) "No bot" else bot(of).name, emptyList())
            grouping == ThreadGrouping.Computer -> ThreadGroup("computer:${computerOf(of)}", ThreadGroupKind.Computer, computerOf(of), emptyList())
            grouping == ThreadGrouping.None -> null
            source?.kind == SourceKind.Routine -> ThreadGroup("routine:${keyOf(of)}:${source.id ?: task.title}", ThreadGroupKind.Routine, task.title, emptyList())
            task.ownFolder -> ThreadGroup(OWN_FOLDER_GROUP, ThreadGroupKind.Folder, "Own folder", emptyList())
            path != null && task.worktree == null && path != bot(of).cwd ->
                ThreadGroup("folder:$path", ThreadGroupKind.Folder, folderName(path), emptyList())
            else -> null
        }
        if (group == null) recent += row
        else groups[group.key] = (groups[group.key] ?: group).let { it.copy(rows = it.rows + row) }
    }
    val ordered = when (grouping) {
        ThreadGrouping.Bot -> roster.map(botKey).distinct().mapNotNull(groups::get)
        ThreadGrouping.Computer -> roster.map { "computer:${computerOf(it)}" }.distinct().mapNotNull(groups::get)
        else -> groups.values.toList()
    }.map { it.copy(rows = it.plans + it.threads) }
    return ThreadSections(needsYou.sortedWith(order), ordered, recent)
}

/**
 * What the Threads list's search finds (desktop `threadItems`): [roster]'s tasks that have a thread whose title or bot's
 * name holds [query] (the box without a bot has no name to match), newest first; all of them for an empty [query].
 */
fun <T> threadMatches(roster: List<T>, bot: (T) -> Bot, keyOf: (T) -> String, query: String, botStatus: (T) -> Boolean = { false }): List<ThreadRow<T>> {
    val words = query.trim()
    return threadRows(roster, bot, keyOf, botStatus).filter { it.task.thread != null }
        .filter { (of, task) -> task.title.contains(words, ignoreCase = true) || !bot(of).plain && bot(of).name.contains(words, ignoreCase = true) }
        .sortedByDescending { it.task.createdAt }
}

/** The Details timeline's sections of tasks, each in the order its rows show. */
data class WorkSections(
    /** The threads that run now in the bot's seats: tasks that need the user, then the working ones (Threads' first card, with its free seats). */
    val threads: List<WorkTask>,
    /** The threads that run now outside its seats, as the host says (`seat: false`: one the user or an outside app
     *  started), in the same order: Threads' second card, rows outside the limit, with the bot's [GroupChat]s. */
    val outside: List<WorkTask>,
    /** The seats taken, as the host says: the Threads heading's `2` of `2 / 3` (a thread the user started takes none). */
    val inUse: Int,
    /** The most the bot runs at once: the Threads heading's `3` of `2 / 3` (`2 / 1` right after it was lowered); null with
     *  no ceiling (`2 / ∞`, no Free rows). */
    val atOnce: Int?,
    /** What waits for a thread, in the order it will be taken. */
    val box: List<WorkTask>,
    /** Tasks that ended in the last day, newest first. */
    val recent: List<WorkTask>,
) {
    /** The threads the bot could still start: the ceiling less the seats taken. */
    val free: Int get() = atOnce?.let { maxOf(0, it - inUse) } ?: 0

    /** Whether the details show Threads: while the bot has work or a group chat ([replying]), and only with a row
     *  to show; threads that take no seat alone leave an unlimited bot no free row. */
    fun showsThreads(replying: Boolean): Boolean =
        (threads.isNotEmpty() || outside.isNotEmpty() || box.isNotEmpty() || replying) && (threads.isNotEmpty() || outside.isNotEmpty() || replying || free > 0)
}

fun workSections(work: List<WorkTask>, maxThreads: Int?): WorkSections {
    val (threads, live) = (work.filter { it.status == WorkStatus.NeedsYou } + work.filter { it.status == WorkStatus.Working }).partition { it.takesSeat }
    // Open plans after them: a plan not started yet stays in Threads, never in Recent.
    val outside = live + work.filter { it.planOpen }
    return WorkSections(threads, outside, inUse = work.count { it.takesSeat }, atOnce = (maxThreads ?: DEFAULT_MAX_THREADS).takeIf { it != UNLIMITED_THREADS },
        box = work.filter { it.status == WorkStatus.Waiting }, recent = work.filter { it.status.ended && !it.planOpen })
}

/** A stopped or failed task can go back to waiting: not another bot's request, which that bot asks again. A routine's runs the routine again. */
fun canRetry(task: WorkTask): Boolean = (task.status == WorkStatus.Failed || task.status == WorkStatus.Stopped) && task.source?.kind != SourceKind.Request

/** A thread has it and it may give way to one that cuts in: only work the bot added, in one of its seats. A routine's
 *  run or another bot's request is stopped, never set aside, and a thread the user started holds no seat to free. */
fun givesWay(task: WorkTask): Boolean = task.status.live && task.source == null && task.seat != false

/**
 * Every thread of the bot is busy, so the task first in line can only start now if a working one gives way, and one may. Not
 * one that follows unfinished work or waits for usage: a free thread wouldn't start it.
 */
fun canCutIn(work: List<WorkTask>, maxThreads: Int?): Boolean {
    val held = work.firstOrNull { it.status == WorkStatus.Waiting }?.wait?.kind.let { it == WaitKind.After || it == WaitKind.Usage || it == WaitKind.LimitReset }
    val full = maxThreads != UNLIMITED_THREADS && work.count { it.takesSeat } >= (maxThreads ?: DEFAULT_MAX_THREADS)
    return !held && work.any(::givesWay) && full
}

/**
 * What the user can do to a task from its row (iOS `WorkAction`): a phrase to look up and its symbol. [StartAnyway] starts a
 * task that waits for usage now, past one at a time; [Settings] opens the bot's settings, where that slowing down is turned off.
 */
enum class WorkAction(val title: String, val symbol: String) {
    Stop("Stop", "stop.fill"), First("First", "arrow.up.to.line"), CutIn("Cut in", "arrow.turn.right.up"),
    StartAnyway("Start anyway", "play.fill"), Settings("Slow down near usage limit", "gearshape"), Drop("Drop", "xmark"),
    Retry("Try again", "arrow.clockwise");

    val destructive: Boolean get() = this == Stop || this == Drop
}

/**
 * What [task]'s row offers among a bot's [work], the one that shows on the row first. [slowNearLimit]: the bot's setting, null
 * from a host without it, which has no Start anyway.
 */
fun workActions(task: WorkTask, work: List<WorkTask>, maxThreads: Int?, slowNearLimit: Boolean? = null): List<WorkAction> = when (task.status) {
    WorkStatus.Working, WorkStatus.NeedsYou -> listOf(WorkAction.Stop)
    WorkStatus.Waiting -> {
        val first = task.id == work.firstOrNull { it.status == WorkStatus.Waiting }?.id
        when {
            task.wait?.kind == WaitKind.Usage && slowNearLimit != null ->
                listOf(WorkAction.StartAnyway, WorkAction.Settings) + (if (first) emptyList<WorkAction>() else listOf(WorkAction.First)) + WorkAction.Drop
            !first -> listOf(WorkAction.First, WorkAction.Drop)
            canCutIn(work, maxThreads) -> listOf(WorkAction.CutIn, WorkAction.Drop)
            else -> listOf(WorkAction.Drop)
        }
    }
    WorkStatus.Failed, WorkStatus.Stopped -> if (canRetry(task)) listOf(WorkAction.Retry, WorkAction.Drop) else listOf(WorkAction.Drop)
    WorkStatus.Done -> listOf(WorkAction.Drop)
}

/** What a task's where line shows before its text. */
enum class WhereKind(val symbol: String) { Folder("folder"), Branch("arrow.triangle.branch"), Own("folder") }

/** Where a task's thread works, as its row and its thread's header say it: [text] after the symbol, and the full [path] a tap copies (null when the host didn't say). */
data class WhereLine(val kind: WhereKind, val text: String, val path: String?) {
    /** Shows [text] as it is: a folder's or a branch's name, not "Own folder". */
    val verbatim: Boolean get() = kind != WhereKind.Own
}

/** The branch of a thread in a worktree of its own, else the folder it works in, the computer's [home] as `~` ([homeRelative]); null for a task no thread has taken. */
fun whereLine(task: WorkTask, home: String): WhereLine? {
    // On another computer: its name before the path there, as the bot names it (`vps:/srv/app`); never this one's `~`.
    task.remote?.let { remote ->
        val kind = if (remote.made != null && remote.made.branch.isNotEmpty()) WhereKind.Branch else WhereKind.Folder
        return WhereLine(kind, remote.named, remote.named)
    }
    val path = task.folder ?: task.worktree?.path?.takeIf(String::isNotEmpty)
    task.worktree?.let { return WhereLine(WhereKind.Branch, it.branch, path) }
    // The folder Codync made for it: a phrase the view looks up, not its id.
    if (task.ownFolder && task.folder != null) return WhereLine(WhereKind.Own, "Own folder", task.folder)
    return task.folder?.let { WhereLine(WhereKind.Folder, homeRelative(it, home), it) }
}

/** [path] with the computer's [home] folder as `~`, on either kind of separator; unchanged outside the home folder or without one. */
fun homeRelative(path: String, home: String): String {
    val root = home.trimEnd('/', '\\')
    if (root.isEmpty() || !path.startsWith(root)) return path
    val rest = path.substring(root.length)
    return if (rest.isEmpty() || rest[0] == '/' || rest[0] == '\\') "~$rest" else path
}

/**
 * The key of the draft the user writes to [botId]'s task [taskId] in its thread (iOS `WorkThread.draftKey`): under the
 * bot's, so it goes with the bot. `item` is what a task was called when drafts were first kept: the key stays, so a
 * draft written before 2.51.0 is still there.
 */
fun threadDraftKey(botId: String, taskId: String) = "$botId/item/$taskId"

/** Whether a bot's folder is in a git repository, as Settings > Workspace says it: a phrase to look up. */
enum class GitState(val title: String) {
    Repo("Git repository"), None("Not a git repository"), Missing("Git isn't installed on this computer")
}

/** [bot]'s [GitState]; null from a host that doesn't say (one before worktrees). A host that doesn't say whether git is installed has it. */
fun gitState(bot: Bot): GitState? = when {
    bot.threadWorktrees == null -> null
    bot.gitInstalled == false -> GitState.Missing
    bot.gitRepo -> GitState.Repo
    else -> GitState.None
}

/** A thread's transcript in two: what the host told the thread first (the task's prompt, folded on top; null when the transcript doesn't reach back to it) and the [rest], oldest first. */
data class ThreadTranscript(val told: Entry?, val rest: List<Entry>)

/** What a thread was told: the host's words (`from: host`), another thread's, or an outside app's (`mcp`), never a message
 *  of the user's. */
val Entry.isToldToThread: Boolean get() = kind == "user" && (data.text("from") == "host" || data["mcp"] is JsonObject)

/** What the screens list of [entries] ([Entry.isShown]): the first thing the host told the thread, and the rest in order (what the host told it later stays in its place). */
fun threadTranscript(entries: List<Entry>): ThreadTranscript {
    val kept = entries.filter(Entry::isShown)
    // Another thread's message, an outside app's or the chat's answer is never what it was told first, even where the
    // transcript starts with one.
    val told = kept.firstOrNull { it.isToldToThread && it.toldLine { phrase -> phrase }.isEmpty() }
    return ThreadTranscript(told, kept.filterNot { it === told })
}

private val Entry.isPendingCard: Boolean get() = isDecision && data.text("status") == "pending" && !isRemoved

/** The choice card a thread waits on: its task's card ([cardId]) among [chat]'s, else the latest of its [own]
 *  transcript's (a plan thread's), while it is pending; a card taken back or answered is none (the desktop's
 *  `waitingCard`, iOS `waitingCard`). The agent goes on after `request_decision`, so it is the thread's last row. */
fun waitingCard(own: List<Entry>, chat: List<Entry>, cardId: String?): Entry? =
    cardId?.let { id -> chat.firstOrNull { it.id == id && it.isPendingCard } } ?: own.lastOrNull { it.isPendingCard }

/** A message of the user's that waits in the thread: what the host told it, the chat passing words on included, never does. */
private val Entry.waitsInThread: Boolean get() = isQueued && !isToldToThread

/** While the thread works, the user's messages that wait above the composer, oldest first (iOS `ThreadTranscript.queue`).
 *  What the host told it stays quoted where it came. */
fun ThreadTranscript.queue(working: Boolean): List<Entry> = if (working) rest.filter { it.waitsInThread }.sortedBy(Entry::seq) else emptyList()

/** [ThreadTranscript.rest] without that queue. */
fun ThreadTranscript.hidingQueue(working: Boolean): List<Entry> = if (working) rest.filterNot { it.waitsInThread } else rest

/**
 * A thread's [entries] with what it ([thread]: its id) put in the bot's [chat] (a file, a voice note, an artifact, a card,
 * answered or not) where it came (`createdAt`), each kept in its order; at the same moment the
 * thread's own first.
 */
fun sharing(entries: List<Entry>, chat: List<Entry>, thread: String): List<Entry> {
    val shared = ArrayDeque(chat.filter { (it.data["thread"] as? JsonObject)?.text("id") == thread })
    val out = mutableListOf<Entry>()
    for (entry in entries) {
        while (shared.firstOrNull()?.let { it.createdAt < entry.createdAt } == true) out += shared.removeFirst()
        out += entry
    }
    return out + shared
}

/** A folder's name: its path's last part (`/` or `\` separated), or the path itself. */
fun folderName(path: String): String = path.split('/', '\\').lastOrNull { it.isNotEmpty() } ?: path

/** Where it works, as a list shows it (CodyncKit `Bot.folderName`): its default project's name; null for its own folder,
 *  which the caller names in its language; or (an older host) its project folder's name. */
val Bot.folderName: String? get() = projects.firstOrNull()?.let(::folderName) ?: if (managedWorkspace) null else folderName(cwd)

/** What a working task's thread does (docs/features/work.md#phases-and-whose-move-it-is): whose move it is. */
@Serializable
enum class ThreadPhase(val wire: String) {
    /** A turn runs. */
    @SerialName("turn") Turn("turn"),
    /** Work its turn left runs in the background (a build, CI): never taken for stuck. */
    @SerialName("background") Background("background"),
    /** It waits on someone ([WorkTask.awaiting]). */
    @SerialName("awaiting") Awaiting("awaiting"),
    /** Nothing runs: the host asked it for its report. */
    @SerialName("settling") Settling("settling");

    companion object {
        fun of(wire: String?): ThreadPhase? = entries.firstOrNull { it.wire == wire }
    }
}

/** Whom a thread in [ThreadPhase.Awaiting] waits on. */
@Serializable
enum class ThreadAwaiting(val wire: String) {
    @SerialName("user") User("user"), @SerialName("chat") Chat("chat"), @SerialName("thread") Thread("thread"),
    @SerialName("bot") Bot("bot"), @SerialName("resend") Resend("resend");

    companion object {
        fun of(wire: String?): ThreadAwaiting? = entries.firstOrNull { it.wire == wire }
    }
}

/** Who started a task: the user (a thread started with a bot or without one), or its bot (its own task, a routine's
 *  run, another bot's request). Only the user's notify. */
@Serializable
enum class ThreadOrigin(val wire: String) {
    @SerialName("user") User("user"), @SerialName("bot") Bot("bot");

    companion object {
        fun of(wire: String?): ThreadOrigin? = entries.firstOrNull { it.wire == wire }
    }
}
