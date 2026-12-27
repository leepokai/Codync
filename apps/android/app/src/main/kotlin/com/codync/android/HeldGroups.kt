package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.isUndelivered

/**
 * What the groups of other computers say, in memory only: the computer that has a group keeps its one copy, so the mirror
 * writes none of their messages, nor the last one a group's row shows, and reads them again after each connection.
 */
internal class HeldGroups {
    private class Held(var last: Bot? = null, val rows: HashMap<String, Entry> = HashMap(), var complete: Boolean = false)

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
        if (held != null && held.rev > entry.rev) return
        if (live && held == null && rows.isNotEmpty() && rows.values.all { it.seq > entry.seq }) return
        rows[entry.id] = entry
    }

    /** Takes [page], the group's newest messages, for those held; what came since rev [since], and what waits here to be sent, stays. */
    fun replace(id: String, page: List<Entry>, since: Long) {
        val held = groups[id] ?: return
        held.rows.values.removeAll { it.rev <= since && !it.isUndelivered }
        held.complete = false
        page.forEach { write(it, live = false) }
    }

    fun entries(): List<Entry> = groups.values.flatMap { it.rows.values }
    fun hasNonce(id: String, nonce: String): Boolean = groups[id]?.rows?.values.orEmpty().any { it.kind == "user" && it.clientNonce == nonce }
    fun hasOlder(id: String, seq: Long): Boolean = groups[id]?.rows?.values.orEmpty().any { it.seq < seq }
    fun isComplete(id: String): Boolean = groups[id]?.complete == true
    fun finish(id: String) { groups[id]?.complete = true }
}
