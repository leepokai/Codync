package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.StatusGroup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Moving a bot in the open list, which keeps its rows in their places while messages move the bots on their computer. */
class RosterReorderTest {
    private val saved = mutableListOf<List<String>>()
    private val refusals = mutableListOf<() -> Unit>()

    /** The list opened as a, b, c; since then a message put c first on its computer. */
    private fun reorder(roster: List<String> = listOf("c", "a", "b")) = RosterReorder().apply {
        this.roster = roster.map { Bot(it) }
        held = listOf("a", "b", "c")
        save = { ids, refused -> saved += ids; refusals += refused }
        for (id in roster) heights[id] = 100
    }
    private fun RosterReorder.shownIds() = shown(roster).map(Bot::id)

    @Test fun talkBackMovesABotPastTheRowThatShowsNextToIt() {
        val list = reorder()
        assertTrue(list.step("a", 1))
        assertEquals(listOf(listOf("b", "a", "c")), saved)
        assertEquals("it shows before the computer has it", listOf("b", "a", "c"), list.shownIds())
        assertEquals("the open list takes the new places", 1, list.moves)
        assertFalse("nothing over it", list.step("b", -1))
        // The next one goes on from there.
        assertTrue(list.step("a", 1))
        assertEquals(listOf("b", "c", "a"), saved.last())
    }

    @Test fun aStepToWhereItsComputerHasTheBotAlreadyShowsToo() {
        val list = reorder(listOf("b", "a", "c"))
        assertTrue(list.step("b", -1))
        assertEquals(listOf("b", "a", "c"), list.shownIds())
        assertEquals(1, list.moves)
        assertNull("nothing to wait for", list.order)
    }

    @Test fun aLiftedRowLeavesTheOthersWhereTheyShowAndPutBackChangesNothing() {
        val list = reorder()
        val drag = list.handle("a")
        drag.start()
        assertEquals(listOf("a", "b", "c"), list.shownIds())
        drag.move(60f)
        assertEquals(listOf("b", "a", "c"), list.shownIds())
        drag.move(-60f)
        drag.end()
        assertEquals("nobody asked for another order", emptyList<List<String>>(), saved)
        assertEquals("its computer's order is the one to show at the next opening", listOf("c", "a", "b"), list.shownIds())
    }

    @Test fun aRowDroppedBetweenTwoOthersIsSavedAmongTheRowsThatShow() {
        val list = reorder()
        list.handle("a").run { start(); move(60f); end() }
        assertEquals(listOf(listOf("b", "a", "c")), saved)
        assertEquals(listOf("b", "a", "c"), list.shownIds())
        // Its computer has it: from here on that order is the one to follow.
        list.roster = listOf("b", "a", "c").map { Bot(it) }
        list.shownIds()
        assertNull(list.order)
    }

    @Test fun aMoveTheComputerDidntTakeShowsNoLonger() {
        val list = reorder()
        list.step("a", 1)
        list.step("a", 1)
        refusals[0]()
        assertEquals("the later move waits for its own answer", listOf("b", "c", "a") to 2, list.shownIds() to list.moves)
        refusals[1]()
        assertEquals("as its computer has them, in the open list too", listOf("c", "a", "b") to 3, list.shownIds() to list.moves)
    }

    @Test fun botsThatDontMoveAmongEachOtherKeepTheirPlacesInTheUsersOrder() {
        val roster = listOf(Bot("pin2", pinned = true), Bot("pin1", pinned = true), Bot("w2", section = "Work"), Bot("b"), Bot("w1", section = "Work"), Bot("new"), Bot("a"))
        assertEquals(listOf("pin1", "pin2", "w1", "a", "w2", "b", "new"), heldOrder(roster, listOf("pin1", "pin2", "w1", "w2", "a", "b")))
        // Grouped by status, a bot stands among those of its group.
        val busy = listOf(Bot("b"), Bot("w", status = "working"), Bot("a"))
        assertEquals(listOf("a", "w", "b"), heldOrder(busy, listOf("w", "a", "b"), group = ::rosterStatus))
    }

    @Test fun aBotWhoseStatusChangedMovesAmongTheRowsOfItsHeading() {
        val statuses = HeldStatuses().apply { holds = true }
        val group = { bot: Bot -> rosterStatus(bot)?.let { statuses.group(bot.id, it) } }
        assertEquals(listOf(StatusGroup.Working, StatusGroup.Working, StatusGroup.Rest),
            listOf(Bot("a", status = "working"), Bot("b", status = "working"), Bot("c")).map(group))
        // "a" finished since: its row stands where it did.
        val list = RosterReorder().apply {
            roster = listOf(Bot("a"), Bot("b", status = "working"), Bot("c"))
            held = listOf("a", "b", "c")
            this.group = group
            save = { ids, _ -> saved += ids }
        }
        assertFalse("nothing over it", list.step("a", -1))
        assertTrue(list.step("a", 1))
        assertEquals(listOf(listOf("b", "a", "c")), saved)
        assertFalse("the next heading's rows are others'", list.step("a", 1))
    }
}
