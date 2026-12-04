package com.codync.android

import androidx.core.content.edit
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.ThreadGrouping
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** Threads' old Sort by status moving to Group by status (2.57.0). */
class ThreadsLayoutTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val prefs = rosterPrefs(context)

    @After fun clear() = prefs.edit { remove("threadsByStatus"); remove("threadsGroup") }

    @Test fun sortByStatusOnStartsGroupedByStatusOnce() {
        prefs.edit { putBoolean("threadsByStatus", true); putString("threadsGroup", ThreadGrouping.Bot.name) }
        ThreadsLayout.moveByStatus(context)
        assertEquals(ThreadGrouping.Status, ThreadsLayout.grouping(context))
        assertFalse(prefs.contains("threadsByStatus"))
    }

    @Test fun sortByStatusOffOrNeverSetKeepsTheGrouping() {
        for (old in listOf(false, null)) {
            prefs.edit { if (old == null) remove("threadsByStatus") else putBoolean("threadsByStatus", old); putString("threadsGroup", ThreadGrouping.Bot.name) }
            ThreadsLayout.moveByStatus(context)
            assertEquals(ThreadGrouping.Bot, ThreadsLayout.grouping(context))
            assertFalse(prefs.contains("threadsByStatus"))
        }
    }
}
