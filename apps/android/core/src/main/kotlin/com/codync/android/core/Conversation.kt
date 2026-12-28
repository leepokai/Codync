package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

val WireJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

@Serializable
data class Entry(
    val id: String,
    val seq: Long,
    val botId: String,
    val rev: Long,
    val kind: String,
    val turn: Long = 0,
    val data: JsonObject = JsonObject(emptyMap()),
    val createdAt: Long = 0,
    val updatedAt: Long = 0,
) {
    val text: String get() = data.text("text").orEmpty()
    val clientNonce: String? get() = data.text("clientNonce")
    val status: String? get() = data.text("status")
    val isDecision: Boolean get() = kind == "notice" && data["decision"]?.jsonPrimitive?.booleanOrNull == true
    /** A choice card's status; null for a value this app doesn't know. */
    val decisionStatus: DecisionStatus? get() = DecisionStatus.entries.firstOrNull { it.wire == status }
    /** A choice card's options, in order. */
    val choices: List<String> get() = (data["choices"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
    /** An answered choice card whose answer the agent hasn't read yet (the computer says why; the card only that it waits). */
    val answerWaits: Boolean get() = data.text("answerWaits") != null
    /** The index of a choice card's suggested option. */
    val recommended: Int? get() = (data["recommended"] as? JsonPrimitive)?.intOrNull
    /** Files the bot shared in this message. */
    val files: List<SharedFile> get() = data["files"]?.let { WireJson.decodeFromJsonElement<List<SharedFile>>(it) }.orEmpty()
    /** The voice note playing at the top of this reply's bubble: only a host that flagged it and whose one file is a
     *  sound; anything else (no flag, no file, a file the computer didn't mark playable) keeps the plain file card. */
    val voiceNote: SharedFile? get() =
        if (data["voiceNote"]?.jsonPrimitive?.booleanOrNull == true) files.firstOrNull()?.takeIf { it.playsInChat } else null
    /** The artifact a bot published in this message (an artifact card), read leniently: its text stands in for it. */
    val artifact: ArtifactCard? get() = (data["artifact"] as? JsonObject)?.let { runCatching { WireJson.decodeFromJsonElement<ArtifactCard>(it) }.getOrNull() }
    /** A message of the user's waiting behind the bot's work: the computer hasn't given it to the agent yet. */
    val isQueued: Boolean get() = kind == "user" && status == "queued"
    /** A queued message the user took back (`unqueue`): it never went out. */
    val isRemoved: Boolean get() = data["removed"]?.jsonPrimitive?.booleanOrNull == true
    /** Whether the screens list it: not a message taken back, nor an option pressed on a choice card that the agent
     *  hasn't read yet, which only its card shows ([answerWaits]). The app's state leaves the rest out (`withRemovals`). */
    val isShown: Boolean get() = !isRemoved && !(isQueued && data.text("from") == "decision")
    /** A queued message Send now handed to the agent, which hasn't said yet whether it takes it: its buttons wait. */
    val isSteering: Boolean get() = data["steering"]?.jsonPrimitive?.booleanOrNull == true
    /** Of memory and context, only a fresh conversation gets a line: memory lives in the bot's memory settings, a
     *  summary keeps the same conversation going, and a kept handoff changed nothing. */
    val isChat: Boolean get() = kind in listOf("user", "permission") ||
        kind == "notice" && "memory" !in data && "memoryFile" !in data && "compaction" !in data &&
            (data["handoff"] as? JsonObject)?.text("status") != "kept" ||
        kind == "agent" && data["final"]?.jsonPrimitive?.booleanOrNull == true
    /** The routine whose run this line announces. The failure notices (`retry`; `error` style from hosts before 2.21)
     *  and "Created routine" (no `runId`) name a routine too. */
    val routineRun: String? get() = data.text("routineId")
        .takeIf { kind == "notice" && "runId" in data && "retry" !in data && data.text("style") != "error" }
    /** The new bot a manager's `Created bot …` line tells of, whose chat a tap opens (host 2.66.2+). */
    val createdBotId: String? get() = data.text("createdBotId").takeIf { kind == "notice" }
    /** A routine run's status line: its "Routine · <name>" or an automatic "Trying again" after a failure, which Show
     *  routine runs off hides. A failure that waits on the user (`error` style), "Created routine" (no `runId`) and a
     *  workflow's lines (a `runId`, no `routineId`) aren't. */
    val isRoutineStatus: Boolean get() =
        kind == "notice" && data.text("routineId") != null && "runId" in data && data.text("style") != "error"
    /** A step the working indicator unfolds: thinking, narration, a tool call or a plan; never the bot's bookkeeping,
     *  nor a call the host didn't flag (one older than 2.25.0 flags none). */
    val isWorkingStep: Boolean get() = when (kind) {
        "thought" -> text.isNotBlank()
        "agent" -> data["final"]?.jsonPrimitive?.booleanOrNull != true && !isPass(text)
        "tool" -> data["bookkeeping"]?.jsonPrimitive?.booleanOrNull == false
        "plan" -> true
        else -> false
    }
    /** A message the user can quote in a reply: theirs, or a final reply (a group member's too). */
    val isReplyable: Boolean get() = kind == "user" || kind == "agent" && data["final"]?.jsonPrimitive?.booleanOrNull == true
    /** The message this one replies to, as the computer quoted it. */
    val replyTo: ReplyQuote? get() = (data["replyTo"] as? JsonObject)?.let { runCatching { WireJson.decodeFromJsonElement<ReplyQuote>(it) }.getOrNull() }
    /** What the composer shows of the message it replies to: its text, or the names of its files. */
    val quotePreview: String get() = text.ifEmpty {
        (files.map { it.name } + (data["attachments"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.text("name") }).joinToString(", ")
    }
    /** How a reply quotes this message until the computer's own quote arrives. */
    val replyQuote: ReplyQuote get() = ReplyQuote(id, if (kind == "user") "user" else data.text("author") ?: botId, quotePreview.take(500))
    /** The quote of the `part` the user selected in this message (`send`'s `replyPart`); the whole message when nothing is
     *  selected, and an artifact card always. */
    fun replyQuote(part: String?): ReplyQuote {
        val quote = replyQuote
        val kept = part?.trim().orEmpty()
        return if (kept.isEmpty() || artifact != null) quote else quote.copy(text = kept.take(PART_CHARACTERS), part = true)
    }

    companion object {
        /** No text, or a pass the host keeps out of the chat (`is_pass` in host/src/chat/group.rs). */
        private fun isPass(text: String) =
            text.trim().trim('"', '.', '*').lowercase().let { it.isEmpty() || it == "(pass)" || it == "pass" }

        fun decode(value: JsonObject): Entry {
            val entry = WireJson.decodeFromJsonElement<Entry>(value)
            require(entry.id.isNotBlank() && entry.botId.isNotBlank() && entry.kind.isNotBlank() && entry.seq >= 0 && entry.rev >= 0) {
                "The computer sent an invalid conversation update."
            }
            // Validate the fields used by rendering before the mirror can checkpoint them.
            val fields = WireJson.decodeFromJsonElement<EntryFields>(entry.data)
            require(fields.callSeconds == null || fields.callSeconds >= 0)
            require(fields.options.orEmpty().all { it.optionId.isNotBlank() })
            require(fields.attachments.orEmpty().all { it.size in 0..MAX_FILE_BYTES && it.name.isNotBlank() })
            return entry
        }
    }
}

const val MAX_FILE_BYTES = 100L * 1024 * 1024

@Serializable
private data class EntryFields(
    val text: String? = null, val clientNonce: String? = null, val status: String? = null,
    val final: Boolean? = null, val title: String? = null, val command: String? = null,
    val detail: String? = null, val output: String? = null, val author: String? = null,
    val options: List<PermissionChoice>? = null, val reactions: List<String>? = null,
    val decision: Boolean? = null, val question: String? = null,
    val choices: List<String>? = null, val recommended: Int? = null,
    val attachments: List<Attachment>? = null, val files: List<SharedFile>? = null,
    val callSeconds: Long? = null,
)
@Serializable internal data class PermissionChoice(val optionId: String, val name: String, val kind: String)
/** A quoted message: its entry, who wrote it (`user` or a bot id) and its text, cut short by the computer; `artifact` when it
 *  quotes an artifact card (the message is about that artifact); `part` when `text` is the part of it the user selected. */
@Serializable data class ReplyQuote(val id: String = "", val author: String = "", val text: String = "", val artifact: String? = null,
    val part: Boolean = false)

/** How much of a selected part a reply keeps, as the computer does. */
private const val PART_CHARACTERS = 4000

/** [width] and [height]: a picture's size in pixels as it shows; missing from other files, and from an older computer. */
@Serializable data class Attachment(val id: String, val name: String, val size: Long, val width: Int? = null, val height: Int? = null) {
    val isImage: Boolean get() = isImageName(name)
}

fun isImageName(name: String) = name.substringAfterLast('.', "").lowercase() in listOf("png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "bmp")
fun isAudioName(name: String) = name.substringAfterLast('.', "").lowercase() in listOf("mp3", "m4a", "wav", "aac")

/** The largest shared image the phone fetches whole to show. */
private const val INLINE_BYTES = 20L * 1024 * 1024

/** What a shared file's preview shows. */
enum class FilePreview(val wire: String) { Pdf("pdf"), Text("text") }

/** A file a bot shared: immutable on the computer, checked against its SHA-256 once downloaded. */
/** [playsInChat]: a sound the chat plays in place, as the computer stamps it; missing (an older computer) means a plain file card. */
@Serializable data class SharedFile(val id: String, val name: String, val size: Long, val sha256: String, val playsInChat: Boolean = false,
    /** How the computer says this file can be shown in the app (`pdf`, `text`); missing means download only. */
    val preview: String? = null,
    /** A picture's size in pixels as it shows; missing from other files, and from an older computer. */
    val width: Int? = null, val height: Int? = null) {
    /** [preview] as this app knows it: a kind it doesn't is download only. */
    val previewKind: FilePreview? get() = FilePreview.entries.firstOrNull { it.wire == preview }

    /** An image small enough to show in the chat. */
    val showsAsImage: Boolean get() = isImageName(name) && size <= INLINE_BYTES

    /** Before any of it is read: a name that can't leave its folder and a hash to check. */
    fun validate() {
        require(size in 0..MAX_FILE_BYTES && sha256.length == 64 && sha256.all { it in "0123456789abcdef" } &&
            name.isNotEmpty() && name.toByteArray(Charsets.UTF_8).size <= 200 && name != "." && name != ".." &&
            '/' !in name && '\\' !in name && name.codePoints().noneMatch { Character.getType(it).toByte() in CONTROLS }) { "Invalid file metadata." }
    }
}

/** Unicode control and format characters, which a file name may not contain. */
private val CONTROLS = setOf(Character.CONTROL, Character.FORMAT)

/** [Waiting]: in the relay's mailbox. [Held]: on this phone, until the computer can be reached. */
@Serializable
enum class SendStatus { Sending, Waiting, Delivering, Failed, Held }

@Serializable
data class PendingSend(
    val nonce: String,
    val botId: String,
    val text: String,
    val createdAt: Long,
    val status: SendStatus = SendStatus.Sending,
    val error: String? = null,
    val files: List<OutgoingFile> = emptyList(),
    /** The message it quotes (`send`'s `replyTo` is its id, and `replyPart` its text when it quotes a selected part), shown on
     *  the bubble until the computer has it. */
    val replyTo: ReplyQuote? = null,
    /** The voice call it was said in (on-device or speech to text). */
    val call: String? = null,
    /** What came from another app rather than the user (iOS `EntryData.pasted`), which memory never takes as their own words. */
    val pasted: List<String> = emptyList(),
) {
    /** The `send` request for it (the relay mailbox's too), with the ids of its uploaded files; with [taskId], to that task's thread. */
    fun body(attachments: List<String> = emptyList(), taskId: String? = null): JsonObject = buildJsonObject {
        put("botId", botId); taskId?.let { put("taskId", it) }; put("text", text); put("clientNonce", nonce)
        replyTo?.let { put("replyTo", it.id); if (it.part) put("replyPart", it.text) }
        call?.let { put("call", it) }
        if (pasted.isNotEmpty()) put("pasted", JsonArray(pasted.map(::JsonPrimitive)))
        if (attachments.isNotEmpty()) put("attachments", JsonArray(attachments.map(::JsonPrimitive)))
    }
}

/** A file a message goes out with: a copy on this phone ([path]), or one already on the computer under the upload id
 *  [upload] (a recalled queued message's, `recallQueued`), which is sent again by that id and has no copy here. */
@Serializable
data class OutgoingFile(val path: String, val name: String, val size: Long, val upload: String? = null) {
    /** What tells it apart from the draft's other files: its copy, or its upload id. */
    val key: String get() = upload ?: path
}

sealed interface MirrorEvent {
    data class Icons(val icons: Map<String, CustomIcon>, val revision: Long = 0) : MirrorEvent
    /**
     * The stream's first event. `network` is null from hosts before the network view.
     * `workflows` defaults to false when the host does not offer them. `agentSetups`: the computer's installs (null from
     * hosts before background installs).
     */
    data class Hello(
        val hostId: String,
        val rev: Long,
        val usage: JsonObject,
        val screen: JsonObject?,
        val network: NetworkView? = null,
        val workflows: Boolean = false,
        val agentSetups: List<AgentSetup>? = null,
    ) : MirrorEvent
    data class BotChanged(val bot: Bot) : MirrorEvent
    data class EntryChanged(val entry: Entry) : MirrorEvent
    /** An entry of a thread's own transcript ([thread]: its id), never a chat's: live only, never a checkpoint. */
    data class ThreadEntryChanged(val thread: String, val entry: Entry) : MirrorEvent
    data class Usage(val value: JsonObject) : MirrorEvent
    data class Screen(val value: JsonObject) : MirrorEvent
    /** An agent's model list the computer just read ([loginProfile] null: the default login): live only, no rev. */
    data class Models(val backend: String, val loginProfile: String?, val models: AgentModels) : MirrorEvent
    /** An artifact was published, updated or renamed (the catch-up replays it too), never a checkpoint. */
    data class ArtifactChanged(val artifact: Artifact) : MirrorEvent
    /** For the voice of a call on this device: live only, never a checkpoint. */
    data class Call(val cue: CallCue) : MirrorEvent
    /** The computer's network changed: live only, never a checkpoint. */
    data class Network(val view: NetworkView) : MirrorEvent
    /** Where the computer's installs stand, after any of them changed (started, asked something, ended): live only, no rev. */
    data class AgentSetups(val setups: List<AgentSetup>) : MirrorEvent
    /** The computer took a new name (a cloud computer renamed from any device): live only, its `hello` says it from now on. */
    data class Name(val name: String) : MirrorEvent
    /** The computer's automatic bot order was switched (from any device): live only, its `hello` says it from now on. */
    data class AutoOrder(val enabled: Boolean) : MirrorEvent
    /** How far the browser of this computer's bots is: live only, its `hello` says it from now on. */
    data class Browser(val state: BrowserState) : MirrorEvent
    /** *Show bot threads' status* was switched (from any device): live only, its `hello` says it from now on. */
    data class BotThreadStatus(val enabled: Boolean) : MirrorEvent
    /** *Resend when the limit resets* was switched (from any device): live only, its `hello` says it from now on. */
    data class AutoResend(val enabled: Boolean) : MirrorEvent
    /** How many days after a thread last finished the computer deletes it (0: never) changed (from any device): live only, its `hello` says it from now on. */
    data class ThreadKeepDays(val days: Int) : MirrorEvent
    /** One of a bot's other computers changed (`botComputers`): live only, no rev; an open Computer tab reads them again. */
    data class BotComputers(val botId: String) : MirrorEvent
    /** A workflow changed. Live only, no `rev`, so it never moves the sync cursor. */
    data class Workflow(val change: WorkflowChanged) : MirrorEvent
    data object Resync : MirrorEvent
    data object Ignored : MirrorEvent

    companion object {
        fun decode(value: JsonObject): MirrorEvent = when (value.text("type")) {
            "icons" -> Icons(decodeCustomIcons(value.getValue("icons")), value["iconsRevision"]?.jsonPrimitive?.longOrNull ?: 0)
            "hello" -> Hello(requireNotNull(value.text("hostId")),
                requireNotNull(value["rev"]?.jsonPrimitive?.longOrNull),
                value["usage"]?.jsonObject ?: JsonObject(emptyMap()), value["screen"]?.takeUnless { it == JsonNull }?.jsonObject,
                value["network"]?.takeUnless { it == JsonNull }?.let { runCatching { NetworkView.decode(it) }.getOrNull() },
                runCatching { value["workflows"]?.jsonPrimitive?.booleanOrNull }.getOrNull() == true,
                value["agentSetups"]?.let { AgentSetup.list(it) })
            "bot" -> BotChanged(HostClient.decode(value.getValue("bot").jsonObject))
            "entry" -> EntryChanged(Entry.decode(value.getValue("entry").jsonObject))
            // One this app can't read is passed over: the catch-up carries none, and the thread's page fetches them again.
            "threadEntry" -> runCatching { ThreadEntryChanged(requireNotNull(value.text("thread")), Entry.decode(value.getValue("entry").jsonObject)) }
                .getOrDefault(Ignored)
            "usage" -> Usage(value.getValue("usage").jsonObject)
            "screen" -> Screen(value.getValue("screen").jsonObject)
            // One this app can't read is passed over: a model panel asks for the list when it opens.
            "models" -> runCatching {
                Models(requireNotNull(value.text("backend")), value.text("loginProfile"), WireJson.decodeFromJsonElement(value.getValue("models")))
            }.getOrDefault(Ignored)
            // One this app can't read is passed over rather than fetching everything again: a card or the Library reads it again.
            "artifact" -> runCatching { ArtifactChanged(Artifact.decode(value.getValue("artifact"))) }.getOrDefault(Ignored)
            "call" -> CallCue.decode(value)?.let(::Call) ?: Ignored
            // One this app can't read is passed over: the next stream's hello carries the view again.
            "network" -> runCatching { Network(NetworkView.decode(value.getValue("network"))) }.getOrDefault(Ignored)
            // Not worth a rewind: what this app can't read is left out, and the next stream's hello carries them again.
            "agentSetups" -> AgentSetups(AgentSetup.list(value["setups"]))
            "name" -> value.text("name")?.let(::Name) ?: Ignored
            "browser" -> BrowserState.decode(value["browser"])?.let(::Browser) ?: Ignored
            "autoOrder" -> value["enabled"]?.jsonPrimitive?.booleanOrNull?.let(::AutoOrder) ?: Ignored
            "botThreadStatus" -> value["enabled"]?.jsonPrimitive?.booleanOrNull?.let(::BotThreadStatus) ?: Ignored
            "autoResend" -> value["enabled"]?.jsonPrimitive?.booleanOrNull?.let(::AutoResend) ?: Ignored
            "threadKeepDays" -> runCatching { value["days"]?.jsonPrimitive?.intOrNull }.getOrNull()?.let(::ThreadKeepDays) ?: Ignored
            // A workflow event this app cannot read is ignored. It has no rev, so sync does not rewind.
            "workflow" -> runCatching { workflowEvent(value) }.getOrDefault(Ignored)
            "botComputers" -> value.text("botId")?.takeIf(String::isNotEmpty)?.let(::BotComputers) ?: Ignored
            "resync" -> Resync
            // Match the existing clients: unknown events do not advance the cursor.
            else -> Ignored
        }
    }
}

private val WORKFLOW_CHANGES = setOf("graph", "enabled", "run", "step", "deleted")

/** A workflow event, or [MirrorEvent.Ignored] when the body is not one this app can apply. */
private fun workflowEvent(value: JsonObject): MirrorEvent {
    val id = value.text("workflowId")?.takeIf { it.isNotBlank() } ?: return MirrorEvent.Ignored
    val change = value.text("change")?.takeIf { it in WORKFLOW_CHANGES } ?: return MirrorEvent.Ignored
    val runId = value["runId"]?.takeUnless { it == JsonNull }?.jsonPrimitive?.content
    val stepId = value.text("stepId")?.takeIf { it.isNotBlank() }
    val enabled = value["enabled"]?.takeUnless { it == JsonNull }?.jsonPrimitive?.booleanOrNull
    return MirrorEvent.Workflow(WorkflowChanged(change, id, runId, stepId, enabled))
}

data class MirrorSnapshot(
    val bots: List<Bot> = emptyList(),
    val entries: List<Entry> = emptyList(),
    val pending: List<PendingSend> = emptyList(),
    val rev: Long = 0,
    val usage: JsonObject = JsonObject(emptyMap()),
    val screen: JsonObject? = null,
    val icons: Map<String, CustomIcon> = emptyMap(),
)

/** A choice card's (`request_decision`) lifecycle, as the host writes it in `status`. */
enum class DecisionStatus(val wire: String) { Pending("pending"), Answered("answered"), Expired("expired") }
