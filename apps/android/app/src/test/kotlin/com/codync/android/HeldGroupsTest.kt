package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.GroupOwner
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HeldGroupsTest {
    private val group = Bot("g", "Launch", kind = "group", lastMessage = "Rex: the plan", ownedBy = GroupOwner("laptop", "here", "g1"), rev = 5)
    private fun entry(id: String, seq: Long, rev: Long, text: String = id, vararg data: Pair<String, String>) = Entry(id, seq, "g", rev = rev, kind = "user",
        data = JsonObject((mapOf("text" to text) + data).mapValues { JsonPrimitive(it.value) }))
    private val held = HeldGroups()
    private val open = Residency(setOf("g"))
    private fun texts(residency: Residency = open) = held.entries(residency).sortedBy(Entry::seq).map { it.text }

    @Test fun `what is stored of another computer's group says nothing said there, and the list still shows it`() {
        val stored = held.keep(group)
        assertNull(stored.lastMessage)
        assertEquals("Rex: the plan", held.shown(stored).lastMessage)
        assertNull("after a relaunch it is read again", HeldGroups().shown(stored).lastMessage)
    }

    @Test fun `a page read again takes the place of what was held, but not of what came since or waits here`() {
        held.keep(group)
        held.write(entry("deleted there", 1, rev = 6), live = true)
        held.write(entry("came since", 4, rev = 9), live = true)
        held.write(entry("waits", 1L shl 52, rev = 7, data = arrayOf("status" to "queued", "waitsFor" to "laptop")), live = true)
        held.replace("g", listOf(entry("page", 3, rev = 0), entry("came since", 4, rev = 0, text = "older copy")), since = 8)
        assertEquals(listOf("page", "came since", "waits"), texts())
    }

    @Test fun `an old message changed there waits to be paged in`() {
        held.keep(group)
        held.replace("g", listOf(entry("newest", 50, rev = 0)), since = 5)
        held.write(entry("old", 2, rev = 6), live = true)
        assertEquals(listOf("newest"), texts())
        assertFalse(held.hasOlder("g", 50))
        held.write(entry("old", 2, rev = 0), live = false)
        assertTrue(held.hasOlder("g", 50))
    }

    @Test fun `a group nobody opens holds a preview, however much is said there`() {
        held.keep(group)
        held.finish("g")
        for (n in 1L..500) {
            held.write(entry("m$n", n, rev = 5 + n), live = true)
            held.entries(Residency(emptySet()))
        }
        assertEquals((471L..500).map { "m$it" }, texts())
        assertFalse("what went is asked of its computer again", held.isComplete("g") || held.hasOlder("g", 471))
        held.write(entry("long", 501, rev = 506, text = "x".repeat(200_000)), live = true)
        assertEquals("its newest always", 1, texts(Residency(emptySet())).size)
    }

    @Test fun `an open group holds its window, and the page asked for before the window grows over it`() {
        held.keep(group)
        for (n in 401L..900) held.write(entry("m$n", n, rev = 5 + n), live = true)
        assertEquals("m601", texts().first())
        assertTrue(held.hasOlder("g", 601))
        val wider = Residency(setOf("g"), windows = mapOf("g" to open.widened("g")))
        assertEquals("m401", texts(wider).first())
        for (n in 301L..400) held.write(entry("m$n", n, rev = 0), live = false)
        assertEquals("a message that comes meanwhile", "m401", texts(wider).first())
        assertEquals("m301", texts(wider.copy(windows = mapOf("g" to wider.widened("g")))).first())
        assertEquals("the chat was left", 30, texts(Residency(emptySet())).size)
    }

    @Test fun `two computers that show one group list it once, as the one that has it does`() {
        fun state(vararg bots: Bot, id: String = "fixture") = AppState(Computer(id, "Studio", "fixture"), bots = bots.toList())
        val owner = state(Bot("g1", "Launch", kind = "group"), id = "laptop")
        val listed = listOf(state(group, Bot("r", "Rex")), owner).withEachGroupOnce()
        assertEquals(listOf(listOf("r"), listOf("g1")), listed.map { s -> s.bots.map { it.id } })
        assertEquals("its own computer isn't on this phone", listOf(listOf("g"), emptyList()), listOf(state(group), state()).withEachGroupOnce().map { s -> s.bots.map { it.id } })
        assertEquals("its own computer is filtered out", listOf("g"), listOf(state(group), owner).withEachGroupOnce(shown = listOf("fixture")).first().bots.map { it.id })
    }
}
