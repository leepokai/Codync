package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Outside
import com.codync.android.core.widgetBots
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetUpdatesTest {
    @Test fun streamingUpdatesDoNotPostponeWidgetRefreshUntilTheStreamEnds() = runTest {
        val statuses = listOf("idle", "working", "needsYou", "failed", "idle", "idle", "needsYou", "working", "idle")
        val feed = flow {
            for (revision in 0..8) {
                val bot = Bot("a", status = "idle", outside = Outside(statuses[revision]))
                emit(widgetBots(mapOf("mac" to listOf(bot))).single().status)
                delay(100)
            }
        }
        var reports = 0
        assertEquals(listOf("idle", "failed", "needsYou", "idle"), feed.widgetUpdates { reports++ }.toList())
        assertEquals(1, reports)
    }
}
