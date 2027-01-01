package com.codync.android

import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetUpdatesTest {
    @Test fun streamingUpdatesDoNotPostponeWidgetRefreshUntilTheStreamEnds() = runTest {
        val feed = flow {
            for (revision in 0..8) {
                emit(revision)
                delay(100)
            }
        }
        assertEquals(listOf(0, 3, 6, 8), feed.widgetUpdates().toList())
    }
}
