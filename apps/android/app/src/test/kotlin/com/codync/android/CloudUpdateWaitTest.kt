package com.codync.android

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CloudUpdateWaitTest {
    @Test fun aCloudUpdateThatNeverLandsStopsReadingAsUpdatingAfterItsWait() = runTest {
        val awaiting = MutableStateFlow(false)
        var stalled: Boolean? = null
        val watch = launch { watchCloudUpdate(awaiting) { stalled = it } }
        runCurrent()
        assertEquals(false, stalled)
        awaiting.value = true
        advanceTimeBy(HOST_UPDATE_WAIT_MS - 1); runCurrent()
        assertEquals(false, stalled)
        advanceTimeBy(1); runCurrent()
        assertEquals(true, stalled)
        // The computer came back on the host this app needs: nothing is stalled, and a later wait starts over.
        awaiting.value = false; runCurrent()
        assertEquals(false, stalled)
        awaiting.value = true
        advanceTimeBy(HOST_UPDATE_WAIT_MS - 1); runCurrent()
        assertEquals(false, stalled)
        watch.cancel()
    }
}
