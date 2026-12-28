package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FallbackRowOrderTest {
    private val rows = FallbackRowOrder(listOf("a", "b", "c"), listOf("opus", "sonnet", "codex"))

    @Test fun removingARowTakesItsStepWithIt() {
        assertEquals(FallbackRowOrder(listOf("a", "c"), listOf("opus", "codex")), rows.removing("b"))
    }

    @Test fun reorderingMovesTheStepsWithTheirRows() {
        assertEquals(FallbackRowOrder(listOf("c", "a", "b"), listOf("codex", "opus", "sonnet")), rows.reordered(listOf("c", "a", "b")))
    }

    /** Another device's save took a step away before the rows caught up: the old last row's trash does nothing. */
    @Test fun removingDoesNothingOnceTheStepsChangedElsewhere() {
        val stale = rows.copy(steps = listOf("opus", "sonnet"))
        assertNull(stale.removing("c"))
        assertNull(stale.removing("a"))
    }

    /** A drag let go over rows the form no longer matches leaves the steps as the form has them. */
    @Test fun reorderingDoesNothingOnceTheStepsChangedElsewhere() {
        assertNull(rows.copy(steps = listOf("opus", "sonnet")).reordered(listOf("c", "b", "a")))
        assertNull(rows.reordered(listOf("c", "b", "x")))
        assertNull(rows.reordered(listOf("c", "c", "a")))
    }
}
