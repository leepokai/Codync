package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ResidencyTest {
    @Test fun `a chat window never shrinks below the default and never passes the ceiling`() {
        val residency = Residency(setOf("a"), windows = mapOf("a" to 500, "b" to 10, "c" to 1_000_000))
        assertEquals(500, residency.limit("a"))
        assertEquals(Residency.DEFAULT_WINDOW, residency.limit("b"))
        assertEquals(Residency.DEFAULT_WINDOW, residency.limit("none"))
        assertEquals(Residency.MAX_WINDOW, residency.limit("c"))
    }

    @Test fun `earlier rows continue only while the shown chat is under the ceiling`() {
        assertTrue(Residency.needsEarlier(0, false))
        assertTrue(Residency.needsEarlier(Residency.MAX_WINDOW - 1, false))
        assertFalse(Residency.needsEarlier(Residency.MAX_WINDOW, false))
        assertFalse(Residency.needsEarlier(0, true))
    }
}
