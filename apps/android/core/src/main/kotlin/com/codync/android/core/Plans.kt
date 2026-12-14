package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull

// Plan threads (docs/plans/plan-threads.md): a thread that reads and plans with the user, read only, saving its plan in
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
 * What keeps a plan thread read only (its row's `hold`), and the words a tap on its read-only line explains it with:
 * the agent's own read-only mode with Codync's check, Codync answering every request, a throwaway copy of the folder, or
 * the OS sandbox (the agent in its usual mode).
 */
@Serializable
enum class PlanHold(val wire: String, val explanation: String) {
    @SerialName("mode") Mode("mode", "The agent's read-only mode and Codync's check keep it from changing anything."),
    @SerialName("gate") Gate("gate", "Codync answers every request it makes: only reading and read-only commands go through."),
    @SerialName("copy") Copy("copy",
        "This agent can't be held read only, so it works on a throwaway copy of the folder; nothing it changes reaches your files."),
    @SerialName("sandbox") Sandbox("sandbox", "The OS sandbox keeps it from changing your files, and the agent works in its usual mode.");

    companion object {
        fun of(wire: String?): PlanHold? = entries.firstOrNull { it.wire == wire }
    }
}

/** The line a plan adds where the OS sandbox doesn't hold it on this computer (a phrase to look up; `{reason}`: the host's words). */
const val PLAN_UNISOLATED = "Plan threads aren't isolated by the OS sandbox on this computer: {reason}"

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
