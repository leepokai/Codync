package com.codync.android

import com.codync.android.core.CompactionTokens
import com.codync.android.core.IdleAdvice
import com.codync.android.design.MenuItem
import org.junit.Assert.assertEquals
import org.junit.Test

class IdleCompactionRowsTest {
    /** Codex's: sure for half an hour, surely gone after a day. */
    private val advice = IdleAdvice(
        IdleAdvice.Time("25 minutes", "Kept for 30", listOf(IdleAdvice.Cost(31, "Maybe"), IdleAdvice.Cost(1440, "Gone"))),
        IdleAdvice.Size(100_000, "Pays off", IdleAdvice.Under(100_000, "Too small")),
        IdleAdvice.Minutes(5, 1440, listOf(30, 60, 120)))
    private val sizes = CompactionTokens(50_000, 960_000, 10_000, listOf(50_000, 100_000))
    private val picked = mutableListOf<Number?>()
    private val asked = mutableListOf<Asked>()

    private fun rows(after: Int? = null, size: Long? = null, sizes: CompactionTokens? = this.sizes): List<MenuItem> =
        IdleControl(advice, after, size, { picked += it }, { picked += it }).rows(sizes, { it }) { asked += it }
    private fun MenuItem.picks(): List<String> = children.orEmpty().filter { it.selected == true }.map { it.title }

    @Test fun `each row shows its value and says what a listed one costs before it is picked`() {
        val (time, size) = rows(after = 60)
        assertEquals(listOf("Idle time" to "1 hour · Maybe", "Chat size" to "Recommended · 100K"), listOf(time, size).map { it.title to it.detail })
        assertEquals(listOf("Recommended · 25 minutes", "30 minutes", "Maybe", "1 hour", "2 hours", "Custom time…"), time.children!!.map { it.title })
        assertEquals("a line, not a choice", listOf("Maybe"), time.children!!.filter { !it.enabled }.map { it.title })
        assertEquals(listOf("Recommended · 100K" to "Pays off", "50K" to "Too small", "100K" to null, "Custom size…" to null), size.children!!.map { it.title to it.detail })
        assertEquals(listOf(listOf("1 hour"), listOf("Recommended · 100K")), listOf(time, size).map { it.picks() })
    }

    @Test fun `one that is not listed is a custom one, typed`() {
        val shown = rows(after = 45, size = 130_000)
        assertEquals(listOf(listOf("Custom time…"), listOf("Custom size…")), shown.map { it.picks() })
        shown.forEach { it.children!!.last().action() }
        assertEquals(listOf(Asked.IdleTime, Asked.IdleSize), asked)
    }

    @Test fun `picking the recommended one clears the user's own`() {
        val (time, size) = rows(after = 45, size = 130_000)
        time.children!![0].action(); size.children!![0].action()
        time.children!![1].action(); size.children!![2].action()
        assertEquals(listOf<Number?>(null, null, 30, 100_000L), picked)
    }

    @Test fun `sizes wait for the window, times do not`() {
        val (time, size) = rows(sizes = null)
        assertEquals(6, time.children!!.size)
        assertEquals(listOf("Recommended · 100K", "Sizes show after the bot's next reply"), size.children!!.map { it.title })
    }
}
