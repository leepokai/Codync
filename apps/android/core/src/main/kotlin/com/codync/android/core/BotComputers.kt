package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

// A bot's other computers (`botComputers`, docs/features/remote-computers.md#the-bots-other-computers): the user's
// other computers in this one's networks, what each lets the bot do there, and what the bot runs there. The host asks
// each computer; the phone only shows the rows and sends the switches. Everything decodes leniently: a row or a field
// this app can't read is left out, never the whole answer.

/** Whether a computer can serve remote work, as the home computer knows it. */
enum class RemoteReach {
    Ready, TooOld, Away;

    companion object {
        /** An unknown word from a newer host reads as away: its row stays, read only. */
        fun decode(value: String?): RemoteReach = when (value) {
            "ready" -> Ready
            "tooOld" -> TooOld
            else -> Away
        }
    }
}

/** Whether the bot's commands on that computer run in its sandbox: on unless the user turned it off there. */
enum class RemoteSandbox(val wire: String) {
    On("on"), Off("off");

    companion object {
        /** Left out by an older computer, which always sandboxes where it can. */
        fun decode(value: String?): RemoteSandbox = if (value == "off") Off else On
    }
}

/** Whether a computer can run the sandbox at all, as it says; null from one too old to say (and to take the switch). */
enum class SandboxSupport {
    Full, Partial, Unsupported;

    companion object {
        fun decode(value: String?): SandboxSupport? = when (value) {
            "full" -> Full
            "partial" -> Partial
            "unsupported" -> Unsupported
            else -> null
        }
    }
}

/** What a computer lets the bot do (or what the bot asked for there): Files, Shell, Use the computer, in [folders]. */
data class RemoteGrant(val files: Boolean = false, val shell: Boolean = false, val screen: Boolean = false, val folders: List<String> = emptyList(),
    val sandbox: RemoteSandbox = RemoteSandbox.On) {
    companion object {
        fun decode(value: JsonElement?): RemoteGrant? {
            val fields = value as? JsonObject ?: return null
            return RemoteGrant(fields.flag("files"), fields.flag("shell"), fields.flag("screen"), fields.strings("folders"),
                RemoteSandbox.decode(fields.scalar("sandbox")))
        }
    }
}

/** One of the bot's background jobs on that computer (`jobs`), each with Stop while it runs. */
data class RemoteJob(val id: String, val command: String, val cwd: String, val running: Boolean, val started: Long, val exitCode: Long?) {
    companion object {
        /** Null for one without an id, which can't be stopped or told apart. */
        fun decode(value: JsonElement?): RemoteJob? {
            val fields = value as? JsonObject ?: return null
            val id = fields.scalar("job")?.takeIf(String::isNotEmpty) ?: return null
            return RemoteJob(id, fields.scalar("command").orEmpty(), fields.scalar("cwd").orEmpty(), fields.flag("running"),
                fields.number("started") ?: 0, fields.number("exitCode"))
        }
    }
}

/** A computer's row status: Online, Away (since it last answered, when it ever did), or its Codync too old for this. */
sealed interface RemoteStatus {
    data object Online : RemoteStatus
    data class Away(val since: Long?) : RemoteStatus
    data object TooOld : RemoteStatus
}

/** One of the bot's other computers, as `botComputers` lists it. */
data class OtherComputer(
    /** The name the bot's tools take (`vps`, or `vps.home` where two networks have one). */
    val computer: String,
    val computerId: String = "",
    val network: String = "",
    val online: Boolean = false,
    val reach: RemoteReach = RemoteReach.Away,
    /** What it allows the bot now; null when nothing. */
    val allowed: RemoteGrant? = null,
    /** What the bot asked for there and waits for someone to allow; null when nothing waits. */
    val pending: RemoteGrant? = null,
    /** Its screen can be used now (its computer access set up there). */
    val computerUse: Boolean = false,
    /** Whether it can run the sandbox; null from a computer too old to say. */
    val sandboxSupport: SandboxSupport? = null,
    /** What its sandbox doesn't hold there, or why it can't run one (the host's words). */
    val sandboxGaps: String = "",
    val os: String = "",
    val version: String = "",
    /** When it last answered (Unix ms); 0 never. */
    val answeredAt: Long = 0,
    /** What the bot runs there; null when the host didn't ask (away, or nothing allowed). */
    val jobs: List<RemoteJob>? = null,
) {
    /** The switch: on while the bot has a grant there or waits for one. */
    val on: Boolean get() = allowed != null || pending != null

    /** It asked for more than it has: "Waiting for Allow on vps" until someone allows it there. */
    val waitsForAllow: Boolean get() = pending != null

    /** The jobs still running there, for its Now list. */
    val running: List<RemoteJob> get() = jobs.orEmpty().filter { it.running }

    /** What the toggles show: what the bot asked for while it waits, else what it has. */
    val shown: RemoteGrant? get() = pending ?: allowed

    /** The user can change it now: it answers and is new enough. Away, the row stays read only; too old, disabled. */
    val editable: Boolean get() = status == RemoteStatus.Online

    /** A new thread's folder may be on it: the bot may read files there. */
    val holdsFolders: Boolean get() = allowed?.files == true

    /** Use the computer can be turned on only while its screen can be used there; one already on can always go off. */
    val screenToggleable: Boolean get() = computerUse || shown?.screen == true

    /** Its Sandbox switch shows: Shell is on and that computer can run the sandbox and says so. */
    val hasSandboxSwitch: Boolean get() = shown?.shell == true && (sandboxSupport == SandboxSupport.Full || sandboxSupport == SandboxSupport.Partial)

    /** Shell is on there and that computer can't run the sandbox: its commands run as they are. */
    val runsUnsandboxed: Boolean get() = shown?.shell == true && sandboxSupport == SandboxSupport.Unsupported

    /** What its row says beside its name. */
    val status: RemoteStatus get() = when {
        reach == RemoteReach.TooOld -> RemoteStatus.TooOld
        online && reach == RemoteReach.Ready -> RemoteStatus.Online
        else -> RemoteStatus.Away(answeredAt.takeIf { it > 0 })
    }

    companion object {
        fun decode(value: JsonElement?): OtherComputer? {
            val fields = value as? JsonObject ?: return null
            val name = fields.scalar("computer")?.takeIf(String::isNotEmpty) ?: return null
            val jobs = (fields["jobs"] as? JsonArray)?.mapNotNull(RemoteJob::decode)
            return OtherComputer(name, fields.scalar("computerId").orEmpty(), fields.scalar("network").orEmpty(), fields.flag("online"),
                RemoteReach.decode(fields.scalar("reach")), RemoteGrant.decode(fields["allowed"]), RemoteGrant.decode(fields["pending"]),
                fields.flag("computerUse"), SandboxSupport.decode(fields.scalar("sandboxSupport")), fields.scalar("sandboxGaps").orEmpty(),
                fields.scalar("os").orEmpty(), fields.scalar("version").orEmpty(), fields.number("answeredAt") ?: 0, jobs)
        }
    }
}

/** Where the Computer tab's Other computers stand. */
sealed interface OtherComputersState {
    data object Loading : OtherComputersState
    /** A host from before remote computers ("unknown method"): the section isn't shown. */
    data object Unsupported : OtherComputersState
    /** The host's own words. */
    data class Failed(val message: String) : OtherComputersState
    data class Loaded(val computers: BotComputers) : OtherComputersState

    companion object {
        /** A list that couldn't be read, by why. */
        fun failure(message: String): OtherComputersState =
            if (message.contains("unknown method", ignoreCase = true)) Unsupported else Failed(message)
    }
}

/** `botComputers`'s answer: whether this computer is in a network at all, and the bot's other computers. */
data class BotComputers(val inNetwork: Boolean = false, val computers: List<OtherComputer> = emptyList(),
    /** This computer is a cloud computer, as it says; the account's own list says it too. */
    val cloud: Boolean = false) {
    /** The computers a new thread's folder may be on, in the order listed. */
    val folderComputers: List<OtherComputer> get() = computers.filter { it.holdsFolders }

    companion object {
        fun decode(value: JsonElement?): BotComputers {
            val fields = value as? JsonObject ?: return BotComputers()
            return BotComputers(fields.flag("inNetwork"), (fields["computers"] as? JsonArray).orEmpty().mapNotNull(OtherComputer::decode),
                fields.flag("cloud"))
        }
    }
}

/**
 * A change to one computer's switch or toggles (`setBotComputer`): only what it names is sent, the host keeps the rest.
 * Shell raises Files and Files lowered lowers Shell there too; every toggle off is the switch off.
 */
data class BotComputerChange(val on: Boolean, val files: Boolean? = null, val shell: Boolean? = null, val screen: Boolean? = null,
    val folders: List<String>? = null, val sandbox: RemoteSandbox? = null) {
    /** Whether it asks that computer for more: a toggle turned on, or its sandbox off. (Adding a folder asks in its own
     * prompt, which carries the warning.) */
    val asksMore: Boolean get() = files == true || shell == true || screen == true || sandbox == RemoteSandbox.Off

    fun body(botId: String, computer: String): JsonObject = buildJsonObject {
        put("botId", botId)
        put("computer", computer)
        put("on", on)
        files?.let { put("files", it) }
        shell?.let { put("shell", it) }
        screen?.let { put("screen", it) }
        sandbox?.let { put("sandbox", it.wire) }
        folders?.let { list -> put("folders", buildJsonArray { list.forEach { add(JsonPrimitive(it)) } }) }
    }

    companion object {
        /** The switch on: Files in [folder], what the switch asks for first. */
        fun turnOn(folder: String) = BotComputerChange(on = true, files = true, folders = listOf(folder))

        /** The Sandbox switch: off waits for Allow on that computer, back on applies at once. */
        fun sandbox(on: Boolean) = BotComputerChange(on = true, sandbox = if (on) RemoteSandbox.On else RemoteSandbox.Off)

        /** [folder] added to [grant]'s folders (once). */
        fun adding(grant: RemoteGrant, folder: String) = BotComputerChange(on = true, folders = (grant.folders + folder).distinct())

        /** [folder] taken out of [grant]'s. */
        fun removing(grant: RemoteGrant, folder: String) = BotComputerChange(on = true, folders = grant.folders - folder)
    }
}

/** A folder on another computer a thread works in (`startThread`'s `setup.remote`, a task's `remote`); kept with its bot. */
@Serializable
data class RemoteFolder(val computer: String, val path: String, val worktree: Boolean = false, val made: Made? = null) {
    /** The worktree that computer made for it, once made. */
    @Serializable
    data class Made(val path: String, val cwd: String, val branch: String)

    /** Where its thread works there: the worktree made for it, else the folder. */
    val cwd: String get() = made?.cwd?.takeIf(String::isNotEmpty) ?: path

    /** `vps:/srv/app`, as the host and the bot name a remote place. */
    val named: String get() = "$computer:$cwd"

    /** As `startThread` takes it. */
    fun body(): JsonObject = buildJsonObject { put("computer", computer); put("path", path) }

    companion object {
        fun decode(value: JsonElement?): RemoteFolder? {
            val fields = value as? JsonObject ?: return null
            val computer = fields.scalar("computer")?.takeIf(String::isNotEmpty) ?: return null
            val path = fields.scalar("path")?.takeIf(String::isNotEmpty) ?: return null
            val made = (fields["made"] as? JsonObject)?.let { m ->
                m.scalar("cwd")?.let { Made(m.scalar("path").orEmpty(), it, m.scalar("branch").orEmpty()) }
            }
            return RemoteFolder(computer, path, fields.flag("worktree"), made)
        }
    }
}

/**
 * A folder typed for another computer, trimmed, when it reads as a full path there (`/srv/app`, `C:\\work`, `C:/work`);
 * else null. That computer takes no `~/app`, which its shell alone would expand.
 */
fun remoteFullPath(typed: String): String? = typed.trim().takeIf { FULL_PATH.containsMatchIn(it) }

private val FULL_PATH = Regex("""^(/|[A-Za-z]:[\\/])""")

/** `remoteBrowse`'s answer: the folders in a folder there (full paths), or with no path the granted folders. */
fun remoteFolders(value: JsonElement?): List<String> = (value as? JsonObject)?.strings("folders").orEmpty()

private fun JsonObject.scalar(key: String): String? = (this[key] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content

private fun JsonObject.flag(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true

private fun JsonObject.number(key: String): Long? = (this[key] as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull

private fun JsonObject.strings(key: String): List<String> =
    (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
