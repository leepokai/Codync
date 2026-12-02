package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.MergedBot
import org.junit.Assert.*
import org.junit.Test

class RosterMoveTest {
    private val roster = listOf(Bot("pin", pinned = true), Bot("a"), Bot("b"), Bot("c"))

    @Test fun moveUpAndDownSwapWithTheNeighbor() {
        assertEquals(listOf("pin", "b", "a", "c"), moved(roster, "b", -1))
        assertEquals(listOf("pin", "a", "c", "b"), moved(roster, "b", 1))
    }

    @Test fun aBotStaysAmongBotsWithItsPinStateAndInsideTheList() {
        assertNull(moved(roster, "a", -1))
        assertNull(moved(roster, "pin", 1))
        assertNull(moved(roster, "c", 1))
        assertNull(moved(roster, "missing", 1))
    }

    @Test fun aBotMovesPastOtherSectionsToTheNextBotInItsOwn() {
        val sectioned = listOf(Bot("pin", pinned = true, section = "Work"), Bot("pin2", pinned = true), Bot("a", section = "Work"),
            Bot("b"), Bot("c", section = "Work"))
        assertEquals(listOf("pin", "pin2", "c", "b", "a"), moved(sectioned, "a", 1))
        assertNull(moved(sectioned, "b", -1))
        assertNull(moved(sectioned, "b", 1))
        // Pinned bots show together whatever their section, so they move among each other.
        assertEquals(listOf("pin2", "pin", "a", "b", "c"), moved(sectioned, "pin", 1))
    }

    @Test fun groupedByStatusABotMovesOnlyAmongItsGroupAndTheOrderKeptIsTheUsersOwn() {
        // Shown: b (working), then a, c (idle). Moving a down passes c, its group's next, and leaves b's place alone (desktop `keepPlaces`).
        val bots = listOf(Bot("a"), Bot("b", status = "working"), Bot("c"))
        assertEquals(listOf("c", "b", "a"), moved(bots, "a", 1, group = ::rosterStatus))
        assertNull(moved(bots, "b", 1, group = ::rosterStatus))
        assertNull(moved(bots, "a", -1, group = ::rosterStatus))
        // Off, it swaps with its neighbor as before.
        assertEquals(listOf("b", "a", "c"), moved(bots, "a", 1))
    }

    @Test fun theLeadIsPlacedAndMovedLikeAnyBot() {
        val bots = listOf(Bot("pin", pinned = true, lastAt = 9), Bot("a", position = 1, lastAt = 5), Bot("lead", lead = true, position = 3, lastAt = 1))
        val sorted = roster(bots)
        assertEquals(listOf("pin", "a", "lead"), sorted.map(Bot::id))
        assertEquals(listOf("pin", "lead", "a"), moved(sorted, "lead", -1))
        assertNull(moved(sorted, "lead", 1))
    }

    @Test fun inTheMergedListTwoComputersBotsWithTheSameIdMoveByKey() {
        val merged = listOf(MergedBot("A", Bot("x")), MergedBot("B", Bot("x")), MergedBot("B", Bot("y")))
        val owners = java.util.IdentityHashMap<Bot, MergedBot>().apply { merged.forEach { put(it.bot, it) } }
        val key = { bot: Bot -> owners.getValue(bot).key }
        assertEquals(listOf("B/x", "A/x", "B/y"), moved(merged.map(MergedBot::bot), "B/x", -1, key))
        assertEquals(listOf("A/x", "B/y", "B/x"), moved(merged.map(MergedBot::bot), "B/x", 1, key))
    }
}
