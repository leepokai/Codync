package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject

/** An ended thread from `olderThreads`: its bot ([botId], which may be the box of threads without a bot) and its task. */
data class OlderThread(val botId: String, val task: WorkTask)

/**
 * A computer's older threads (`olderThreads`, the ones past the day a bot's `work` keeps), newest first, page by page;
 * [more] while it holds older ones still.
 */
data class OlderThreads(
    val threads: List<OlderThread> = emptyList(),
    val more: Boolean = true,
    /** Ended threads that left their bot's `work` (past its last day) while connected, as they last read. */
    val kept: List<OlderThread> = emptyList(),
    /** Threads dropped here: their bot's next `work` without them doesn't keep them. */
    val dropped: Set<Pair<String, String>> = emptySet(),
    /**
     * Listed as last read (the phone's mirror, or before a reconnect): still shown, so the Threads list keeps its order,
     * until the first page asked again replaces them (iOS `OlderThreadList.stale`).
     */
    val stale: Boolean = false,
) {
    /** Where the next page starts: the end of the oldest paged; null before the first (stale rows count for none). */
    val before: Long? get() = if (stale) null else threads.mapNotNull { it.task.endedAt }.minOrNull()

    /** Every row listed, a kept one over its paged row, as the mirror saves them. */
    val shown: List<OlderThread> get() = (kept + threads).distinctBy { it.botId to it.task.id }

    /** [botId]'s tasks among them: a kept one over its paged row. */
    fun of(botId: String): List<WorkTask> = shown.filter { it.botId == botId }.map { it.task }

    /**
     * What was read may be stale (a new hello, another Delete old threads): it stays listed until the first page comes.
     * The rows kept from `work` so far join the stale ones; one kept from here on stays over the first page.
     */
    fun restarted(): OlderThreads = copy(threads = shown, kept = emptyList(), more = true, stale = true)

    /** [page] after these, without a thread already held, and whether the computer has more; the first page after
     * [restarted] replaces the stale rows. */
    operator fun plus(page: OlderThreads): OlderThreads {
        // A thread dropped meanwhile (the page may have been asked before the drop reached the computer) stays out.
        val fresh = page.threads.filter { (it.botId to it.task.id) !in dropped }
        if (stale) return copy(threads = fresh, more = page.more, stale = false)
        val held = threads.mapTo(HashSet()) { it.botId to it.task.id }
        return copy(threads = threads + fresh.filter { (it.botId to it.task.id) !in held }, more = page.more)
    }

    /** The rows [shown], as a page the phone's mirror keeps ([cached] reads it back). */
    fun encode(): JsonObject {
        val rows = shown
        val tasks = WireJson.encodeToJsonElement(WorkSerializer, rows.map { it.task }).jsonArray
        return JsonObject(mapOf("threads" to JsonArray(tasks.zip(rows) { task, row -> JsonObject(task.jsonObject + ("botId" to JsonPrimitive(row.botId))) })))
    }

    /** [botId]'s `work` went from [was] to [now]: an ended thread it no longer carries stays listed, as it last read. */
    fun keep(botId: String, was: List<WorkTask>, now: List<WorkTask>): OlderThreads {
        val carried = now.mapTo(HashSet()) { it.id }
        val left = was.filter { it.endedAt != null && it.id !in carried && (botId to it.id) !in dropped }
        if (left.isEmpty()) return this
        val ids = left.mapTo(HashSet()) { it.id }
        return copy(kept = kept.filterNot { it.botId == botId && it.task.id in ids } + left.map { OlderThread(botId, it) })
    }

    /** [thread], read on its own (a chat's row opened it): listed over its paged row, moving no page. */
    fun found(thread: OlderThread): OlderThreads =
        copy(kept = kept.filterNot { it.botId == thread.botId && it.task.id == thread.task.id } + thread)

    /** [taskId] of [botId] dropped (`dropWork`): out of the list, and not kept once it leaves its bot's `work`. */
    fun drop(botId: String, taskId: String): OlderThreads = copy(
        threads = threads.filterNot { it.botId == botId && it.task.id == taskId },
        kept = kept.filterNot { it.botId == botId && it.task.id == taskId },
        dropped = dropped + (botId to taskId),
    )

    /**
     * [taskId] of [botId] renamed [title] (`renameWork`): an older thread leaves its bot's `work`, so no sync brings it.
     * It reads as the computer saved it, on one line with single spaces.
     */
    fun retitle(botId: String, taskId: String, title: String): OlderThreads {
        val saved = title.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
        fun List<OlderThread>.named() = map { if (it.botId == botId && it.task.id == taskId) it.copy(task = it.task.copy(title = saved)) else it }
        return copy(threads = threads.named(), kept = kept.named())
    }

    companion object {
        /** A page as the computer answers it; each row is read on its own, so one this app can't read is left out alone. */
        fun decode(value: JsonObject): OlderThreads = OlderThreads(
            (value["threads"] as? JsonArray).orEmpty().mapNotNull { row ->
                val botId = ((row as? JsonObject)?.get("botId") as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return@mapNotNull null
                WireJson.decodeFromJsonElement(WorkSerializer, JsonArray(listOf(row))).firstOrNull()?.let { OlderThread(botId, it) }
            },
            (value["more"] as? JsonPrimitive)?.booleanOrNull == true,
        )

        /** The rows the mirror kept ([encode]): shown until the first page replaces them. */
        fun cached(value: JsonObject): OlderThreads = decode(value).copy(more = true, stale = true)
    }
}

/** A bot's [work] with the [older] tasks it doesn't hold after it: the bot's own row of a task wins. */
fun mergedWork(work: List<WorkTask>, older: List<WorkTask>): List<WorkTask> {
    if (older.isEmpty()) return work
    val held = work.mapTo(HashSet()) { it.id }
    return work + older.filter { it.id !in held }
}
