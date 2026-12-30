package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The same cases as iOS `OneLineTests`. */
class OneLineTest {
    @Test fun `line breaks become spaces`() {
        for ((text, line) in listOf(
            "Sprint planning" to "Sprint planning",
            "Sprint\nplanning" to "Sprint planning",
            "\r\nSprint\r\n\r\nplanning\n" to "Sprint planning",
            "Sprint\u2028planning" to "Sprint planning",
            "\n" to "",
            "" to "",
        )) assertEquals(line, OneLine.text(text))
    }

    @Test fun `a Return typed in ends the typing`() {
        for ((old, new) in listOf("Sprint" to "Sprint\n", "Sprint planning" to "Sprint\n planning", "" to "\n"))
            assertNull(OneLine.edited(old, new))
    }

    @Test fun `any other edit stays on one line`() {
        for ((old, new, kept) in listOf(
            Triple("Sprint", "Sprint ", "Sprint "),
            Triple("Sprint", "Sprin", "Sprin"),
            Triple("Sprint", "Sprint", "Sprint"),
            Triple("Sprint", "Sprint planning\nfor May\n", "Sprint planning for May"),
            Triple("", "Sprint\nplanning", "Sprint planning"),
        )) assertEquals(kept, OneLine.edited(old, new))
    }
}
