package com.codync.android.design

import org.junit.Assert.assertEquals
import org.junit.Test

class NavStackKeysTest {
    @Test fun pagesWithTheirOwnKeysAllStay() {
        assertEquals(listOf("list", "a", "b"), onePerKey(listOf("list", "a", "b")) { it })
    }

    /** A page pushed again over itself (two conversations opened from each other) is one page, not two slots under one key. */
    @Test fun aKeyThatComesAgainGoesBackToItsPlace() {
        assertEquals(listOf("list", "a"), onePerKey(listOf("list", "a", "a")) { it })
        assertEquals(listOf("list", "a"), onePerKey(listOf("list", "a", "b", "a")) { it })
    }

    @Test fun theNewerPageTakesTheKeysPlace() {
        assertEquals(listOf(1 to "list", 2 to "new"), onePerKey(listOf(1 to "list", 2 to "old", 2 to "new")) { it.first })
    }
}
