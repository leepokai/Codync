package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MergedRosterTest {
    private val a = listOf("a1", "a2", "a3").map { MergedBot("A", Bot(it)) }
    private val b = listOf("b1", "b2").map { MergedBot("B", Bot(it)) }
    private fun keys(items: List<MergedBot>) = items.map(MergedBot::key)
    /** Each host's order as [items] has it. */
    private fun hosts(items: List<MergedBot>) = { computer: String -> items.filter { it.computerId == computer }.map { it.bot.id } }

    @Test fun nothingSavedListsComputerByComputer() {
        assertEquals(keys(a + b), keys(mergedRoster(a + b, emptyList())))
    }

    @Test fun aBotOfOneComputerDroppedAmongAnothersStaysThereWithoutChangingEitherHostsOrder() {
        val dropped = listOf("A/a1", "B/b1", "A/a2", "A/a3", "B/b2")
        val merged = mergedRoster(a + b, dropped)
        assertEquals(dropped, keys(merged))
        assertEquals(mapOf("A" to listOf("a1", "a2", "a3"), "B" to listOf("b1", "b2")), computerOrders(merged, hosts(a + b)))
    }

    @Test fun filteredToOneComputerItIsThatHostsOrder() {
        // The hosts' orders changed since (another device reordered): the slots keep the interleaving, each host its order.
        val a = listOf("a3", "a1", "a2").map { MergedBot("A", Bot(it)) }
        val merged = mergedRoster(a + b, listOf("A/a1", "B/b1", "A/a2", "A/a3", "B/b2"))
        assertEquals(listOf("A/a3", "B/b1", "A/a1", "A/a2", "B/b2"), keys(merged))
    }

    @Test fun unaccountedBotsFollowTheirComputersLastAndGoneKeysLeaveNoSlot() {
        val c = listOf(MergedBot("C", Bot("c1")))
        val merged = mergedRoster(a + b + c, listOf("B/b1", "A/gone", "A/a1", "X/x"))
        assertEquals(listOf("B/b1", "B/b2", "A/a1", "A/a2", "A/a3", "C/c1"), keys(merged))
    }

    // Each host sorts its pinned bots first: a drop that left the pins' slots among the rest's would spring back.
    @Test fun pinnedBotsOfEveryComputerStayOnTopAndADropBelowThemHolds() {
        val items = listOf(MergedBot("A", Bot("a1", pinned = true)), MergedBot("A", Bot("a2")), MergedBot("B", Bot("b1", pinned = true)),
            MergedBot("B", Bot("b2")))
        assertEquals(listOf("A/a1", "B/b1", "A/a2", "B/b2"), keys(mergedRoster(items, emptyList())))
        val dropped = listOf("A/a1", "B/b1", "B/b2", "A/a2")
        val merged = mergedRoster(items, dropped)
        assertEquals(dropped, keys(merged))
        assertTrue(holds(merged))
        assertEquals(mapOf("A" to listOf("a1", "a2"), "B" to listOf("b1", "b2")), computerOrders(merged, hosts(items)))
        // Before the fix's band split, this order sprang back.
        assertFalse(holds(listOf(items[0], items[3], items[1], items[2])))
    }

    @Test fun sameNamedSectionsAcrossComputersTellEachHostItsSectionsOrderInPlace() {
        val work = listOf(MergedBot("A", Bot("w1", section = "Work")), MergedBot("A", Bot("a1")), MergedBot("A", Bot("w2", section = "Work")),
            MergedBot("B", Bot("v1", section = "Work")), MergedBot("B", Bot("v2", section = "Work")))
        assertEquals(listOf("A/w1", "A/w2", "B/v1", "B/v2", "A/a1"), keys(mergedRoster(work, emptyList())))
        val dropped = listOf(work[4], work[0], work[2], work[3], work[1])
        assertTrue(holds(dropped))
        val orders = computerOrders(dropped, hosts(work))
        assertEquals(mapOf("A" to listOf("w1", "a1", "w2"), "B" to listOf("v2", "v1")), orders)
        // The hosts took it: the list reads back as dropped.
        val synced = orders.flatMap { (computer, ids) -> ids.map { id -> work.first { it.computerId == computer && it.bot.id == id } } }
        assertEquals(keys(dropped), keys(mergedRoster(synced, savedOrder(emptyList(), keys(dropped)))))
    }

    // A drag group is a band and a section: one computer's order changing elsewhere doesn't flip another group's interleaving.
    @Test fun aHostReorderingItsBotsInAnotherSectionKeepsTheOrderDraggedInThisOne() {
        val x = { computer: String, id: String -> MergedBot(computer, Bot(id, section = "X")) }
        val plain = { computer: String, id: String -> MergedBot(computer, Bot(id)) }
        val saved = listOf("A/a1", "B/b4", "B/b2", "A/a2", "B/b1")
        val section = { items: List<MergedBot> -> keys(mergedRoster(items, saved).filter { it.bot.section == "X" }) }
        assertEquals(listOf("B/b2", "A/a2"), section(listOf(plain("A", "a1"), x("A", "a2"), plain("B", "b4"), x("B", "b2"), plain("B", "b1"))))
        assertEquals(listOf("B/b2", "A/a2"), section(listOf(plain("A", "a1"), x("A", "a2"), plain("B", "b1"), plain("B", "b4"), x("B", "b2"))))
    }

    @Test fun aDragWhileAComputerIsFilteredOutKeepsItsSlots() {
        val saved = listOf("A/a1", "C/c1", "B/b1", "C/c2", "A/a2")
        assertEquals(listOf("A/a1", "C/c1", "A/a2", "C/c2", "B/b1"), savedOrder(saved, listOf("A/a1", "A/a2", "B/b1")))
        assertEquals(listOf("A/a1", "B/b1"), savedOrder(emptyList(), listOf("A/a1", "B/b1")))
    }
}
