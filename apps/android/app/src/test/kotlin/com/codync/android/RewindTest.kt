package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** The message box after a rewind: the rewound text first, and an unsent draft kept after it. */
class RewindTest {
    @Test fun aRewindKeepsAnUnsentDraftAfterTheRewoundText() {
        assertEquals("fix the build", refilled("fix the build", null))
        assertEquals("fix the build", refilled("fix the build", "  \n"))
        assertEquals("fix the build\n\nand the tests", refilled("fix the build", " and the tests \n"))
        assertEquals("half typed", refilled("", "half typed"))
    }
}
