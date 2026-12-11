package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

class PlanLinkStackTest {
    @Test fun aNewPageGoesOnTop() {
        assertEquals(listOf("plan", "work"), pushed(listOf("plan"), "work"))
    }

    @Test fun aPageAlreadyInTheStackIsGoneBackTo() {
        assertEquals(listOf("plan"), pushed(listOf("plan", "work"), "plan"))
        assertEquals(listOf("a", "plan"), pushed(listOf("a", "plan", "work", "b"), "plan"))
    }

    @Test fun theTopPageLeavesTheStackAsItIs() {
        assertEquals(listOf("plan", "work"), pushed(listOf("plan", "work"), "work"))
    }
}
