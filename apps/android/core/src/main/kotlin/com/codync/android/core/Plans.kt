package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull

// Plan threads (docs/features/plan-threads.md): a thread that reads and plans with the user, held read only by the OS sandbox, saving its plan in
// versions; work starts from it on the user's word. What a plan's row, its entries and `readPlan` carry.

/** What a task is (its row's `kind`): work, or a plan thread's plan. One this app doesn't know reads as work. */
@Serializable
enum class TaskKind(val wire: String) {
    @SerialName("work") Work("work"), @SerialName("plan") Plan("plan");

    companion object {
        fun of(wire: String?): TaskKind = entries.firstOrNull { it.wire == wire } ?: Work
    }
}

/** A plan as its row and `readPlan`'s `versions` list it: its [version], the [title] of that version, when it was saved. */
@Serializable
data class PlanDoc(val version: Int, val title: String = "", val savedAt: Long = 0) {
    companion object {
        /** One read leniently: none without a version. */
        fun decode(value: JsonElement?): PlanDoc? {
            val fields = value as? JsonObject ?: return null
            val version = (fields["version"] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.toInt()?.takeIf { it > 0 } ?: return null
            val title = (fields["title"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
            val savedAt = (fields["savedAt"] as? JsonPrimitive)?.doubleOrNull?.toLong() ?: 0
            return PlanDoc(version, title, savedAt)
        }
    }
}

/** A working task started from a plan (its row's `fromPlan`): the plan's [task] and the [version] it started from. */
@Serializable
data class FromPlan(val task: String, val version: Int) {
    companion object {
        fun decode(value: JsonElement?): FromPlan? {
            val fields = value as? JsonObject ?: return null
            val task = (fields["task"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() } ?: return null
            val version = (fields["version"] as? JsonPrimitive)?.doubleOrNull?.toInt() ?: return null
            return FromPlan(task, version)
        }
    }
}

/**
 * What a tap on a plan thread's read-only line says (a phrase to look up; iOS `WorkTask.planHoldExplanation`), only where
 * the host says the OS sandbox holds it. Null for any other [WorkTask.hold] (a host before 2.64.0 also held plans without
 * the sandbox) or none: the line then says only that the plan is read only.
 */
val WorkTask.planHoldExplanation: String?
    get() = if (hold == "sandbox") "The OS sandbox keeps it from changing your files, and the agent works in its usual mode." else null

/**
 * Why a bot's chat opens no plan thread on this computer (the bot's `planUnavailable`, iOS `PlanUnavailable`): the OS
 * sandbox can't hold its agent there. Its Plan items stay listed and show [text] instead of opening one. [reason] is the
 * host's word (`agent`, `computer`, `temp_folder`, `agent_folder`, `data_folder`), kept as said, so one a newer host adds still holds
 * the plan back; [text] is what the user reads ("Plan mode isn't available here: …").
 */
@Serializable
data class PlanUnavailable(val reason: String = "unknown", val text: String) {
    companion object {
        /** The line under a Plan item it holds back (a phrase to look up). */
        const val ITEM_DETAIL = "Not available here"
    }
}

/** A bot's `planUnavailable`, lenient: one this app can't read (no text) is none, never a lost bot. */
internal object PlanUnavailableSerializer : KSerializer<PlanUnavailable?> {
    private val plain = PlanUnavailable.serializer().nullable
    override val descriptor = plain.descriptor
    override fun serialize(encoder: Encoder, value: PlanUnavailable?) = plain.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): PlanUnavailable? {
        val json = decoder as? JsonDecoder ?: return plain.deserialize(decoder)
        val fields = json.decodeJsonElement() as? JsonObject ?: return null
        return runCatching { json.json.decodeFromJsonElement(PlanUnavailable.serializer(), fields) }.getOrNull()
    }
}

/** A plan's text as `readPlan` answers it: the [version] asked for (the latest by default), and every version, newest first. */
@Serializable
data class PlanText(val version: Int, val title: String = "", val text: String = "", val savedAt: Long = 0,
    val versions: List<PlanDoc> = emptyList()) {
    companion object {
        /** `readPlan`'s answer; null for one this app can't read. */
        fun decode(value: JsonElement): PlanText? {
            val fields = value as? JsonObject ?: return null
            val doc = PlanDoc.decode(fields) ?: return null
            val text = (fields["text"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
            val versions = (fields["versions"] as? JsonArray).orEmpty().mapNotNull(PlanDoc::decode)
            return PlanText(doc.version, doc.title, text, doc.savedAt, versions)
        }
    }
}

/** What `readPlan` says before the plan thread saved a plan: the sheet then says "No plan saved yet". */
fun isNoPlanYet(error: String?): Boolean = error?.contains("no plan saved yet", ignoreCase = true) == true

/** The plan thread a chat notice opens (`data.planThread`, on `Planning · …` and `Working from plan · …`): its task id and title. */
data class PlanLink(val id: String, val title: String)

val Entry.planLink: PlanLink? get() {
    val link = data["planThread"] as? JsonObject ?: return null
    val id = (link["id"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotEmpty() } ?: return null
    return PlanLink(id, (link["title"] as? JsonPrimitive)?.contentOrNull.orEmpty())
}

/** The version a `Plan saved · v3 · …` row in a plan thread opens (`data.planDoc`). */
val Entry.savedPlan: PlanDoc? get() = if (kind == "notice") PlanDoc.decode(data["planDoc"]) else null

/** The chat's last messages a plan thread opened with (`data.planContext` on its first message), folded as "From the chat". */
val Entry.planContext: String? get() = (data["planContext"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }

/** A plan's links to the work started from it, and a working thread's to its plan, each a task of the same bot. */
data class PlanLinks(
    /** The working threads started from it (`Working · <title>`), those [work] still holds, in the order they started. */
    val working: List<WorkTask>,
    /** The plan it started from (`From plan · <title> · v<version>`), and that version; null for none, or one [work] lacks. */
    val from: Pair<WorkTask, Int>?,
) {
    val isEmpty: Boolean get() = working.isEmpty() && from == null
}

/** [task]'s [PlanLinks] among its bot's [work] (older threads included). */
fun planLinks(task: WorkTask, work: List<WorkTask>): PlanLinks {
    val byId = work.associateBy { it.id }
    val working = if (task.kind == TaskKind.Plan) task.started.mapNotNull(byId::get) else emptyList()
    val from = task.fromPlan?.let { link -> byId[link.task]?.let { it to link.version } }
    return PlanLinks(working, from)
}
