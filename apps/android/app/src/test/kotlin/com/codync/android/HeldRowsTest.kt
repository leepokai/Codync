package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** A list open under a finger keeps its rows in their places. */
class HeldRowsTest {
    private data class Row(val id: String, val line: String = "")

    private val held = HeldRows<List<Row>> { now, held -> now.standingAs(held, Row::id) }
    private fun rows(vararg ids: String) = ids.map { Row(it) }

    @Test fun aNewMessageChangesARowButNotItsPlace() {
        held.inPlace(rows("a", "b", "c"), 1)
        // "c" got a message, which puts it first in the list's own order.
        val now = listOf(Row("c", "Working…"), Row("a"), Row("b"))
        assertEquals(listOf(Row("a"), Row("b"), Row("c", "Working…")), held.inPlace(now, 1))
        // The next opening shows the new order.
        held.release()
        assertEquals(now, held.inPlace(now, 1))
    }

    @Test fun whatTheUserArrangesShowsAtOnceAndIsHeldFromThereOn() {
        held.inPlace(rows("a", "b"), 1)
        // A pin, a fold, a filter, or a bot that came or went.
        assertEquals(rows("b", "a"), held.inPlace(rows("b", "a"), 2))
        assertEquals(rows("b", "a"), held.inPlace(rows("a", "b"), 2))
        assertEquals(rows("a"), held.inPlace(rows("a"), 3))
    }

    @Test fun aHeadingThatIsGoneKeepsItsRoomUntilTheNextOpening() {
        held.inPlace(rows("working", "a", "idle", "b"), 1)
        // "a" is done, so nothing works any more: its row stays where the finger expects it.
        assertEquals(rows("working", "a", "idle", "b"), held.inPlace(rows("idle", "a", "b"), 1))
    }
}
