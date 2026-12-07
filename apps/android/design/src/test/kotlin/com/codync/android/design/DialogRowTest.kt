package com.codync.android.design

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DialogRowTest {
    @Test fun `answers share one row while they fit`() {
        // Cancel and a short answer in the 284 of a phone card: equal halves.
        assertEquals(listOf(138, 138), DialogRow.widths(listOf(83, 110), 284, 8))
        // "Delete group chat" is wider than half but fits beside Cancel: each its own width plus half of what's left.
        assertEquals(listOf(97, 179), DialogRow.widths(listOf(83, 165), 284, 8))
        // "Delete bot and its conversation" doesn't fit beside Cancel: they stack.
        assertNull(DialogRow.widths(listOf(83, 260), 284, 8))
        assertNull(DialogRow.widths(emptyList(), 284, 8))
    }

    @Test fun `stacked answers put Cancel last`() {
        assertEquals(listOf(1, 0), DialogRow.stackOrder(2, cancelFirst = true))
        assertEquals(listOf(1, 2, 0), DialogRow.stackOrder(3, cancelFirst = true))
        assertEquals(listOf(0, 1), DialogRow.stackOrder(2, cancelFirst = false))
        assertEquals(listOf(0), DialogRow.stackOrder(1, cancelFirst = true))
    }
}
