package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.isUndelivered

/**
 * What the groups of other computers say, in memory only: the computer that has a group keeps its one copy, so the mirror
 * writes none of their messages, nor the last one a group's row shows, and reads them again after each connection.
 */
internal class HeldGroups {
    /** A message and how long it is as the computer sent it, which counts against what a chat may hold. */
    private class Row(val entry: Entry) { val length = entry.data.toString().length }

    private class Held(var last: Bot? = null, val rows: HashMap<String, Row> = HashMap(), var complete: Boolean = false) {
        fun newest(limit: Int, budget: Long): List<Entry> =
            newestWindow(rows.values.sortedByDescending { it.entry.seq }.asSequence().map { StoredRow(it.length) { it.entry } }, limit, budget)

        fun keep(kept: List<Entry>) {
            if (kept.size == rows.size) return
            rows.keys.retainAll(kept.mapTo(HashSet()) { it.id })
            complete = false
        }
    }

    private val groups = HashMap<String, Held>()

    operator fun contains(id: String): Boolean = id in groups

    /** [bot], another computer's group, as it may be stored; what it last said is held here. */
    fun keep(bot: Bot): Bot {
        groups.getOrPut(bot.id, ::Held).last = bot
        return bot.copy(lastMessage = null)
    }

    /** A stored [bot] with what its group last said, if that was heard since the app started. */
    fun shown(bot: Bot): Bot = groups[bot.id]?.last?.let { bot.copy(lastMessage = it.lastMessage) } ?: bot

    fun drop(id: String) { groups.remove(id) }
    fun clear() = groups.clear()
    fun dropMessages() = groups.values.forEach { it.rows.clear(); it.complete = false }

    /** Holds [entry] unless a newer copy is held. A [live] row older than those held waits to be paged in: it would hide the gap before it. */
    fun write(entry: Entry, live: Boolean) {
        val rows = groups.getValue(entry.botId).rows
        val held = rows[entry.id]
        if (held != null && held.entry.rev > entry.rev) return
        if (live && held == null && rows.isNotEmpty() && rows.values.all { it.entry.seq > entry.seq }) return
        rows[entry.id] = Row(entry)
    }

    /** Takes [page], the group's newest messages, for those held; what came since rev [since], and what waits here to be sent, stays. */
    fun replace(id: String, page: List<Entry>, since: Long) {
        val held = groups[id] ?: return
        held.rows.values.removeAll { it.entry.rev <= since && !it.entry.isUndelivered }
        held.complete = false
        page.forEach { write(it, live = false) }
    }

    /**
     * As much of each group as [residency] gives any chat. The rows past it go, as nothing else would ever drop them: the
     * computer that has the group is asked for them again. An open chat keeps one page more, so the one just asked for is
     * still there when its window grows over it; a snapshot that wants no messages drops none.
     */
    fun entries(residency: Residency): List<Entry> = groups.flatMap { (id, held) ->
        if (id !in residency.full) return@flatMap held.newest(residency.preview, Residency.PREVIEW_BYTES).also { if (residency.preview > 0) held.keep(it) }
        val (shown, kept) = residency.limit(id) to residency.widened(id)
        held.keep(held.newest(kept, Residency.budget(kept)))
        held.newest(shown, Residency.budget(shown))
    }

    fun hasNonce(id: String, nonce: String): Boolean = entries(id).any { it.kind == "user" && it.clientNonce == nonce }
    fun hasOlder(id: String, seq: Long): Boolean = entries(id).any { it.seq < seq }
    private fun entries(id: String): List<Entry> = groups[id]?.rows?.values.orEmpty().map { it.entry }
    fun isComplete(id: String): Boolean = groups[id]?.complete == true
    fun finish(id: String) { groups[id]?.complete = true }
}
