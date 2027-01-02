package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.WireJson
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

/** Whether a new thread's page can be written on. */
class StartsThreadsTest {
    private fun startsThreads(hello: String?) =
        AppState(Computer("fixture", "Studio", "fixture"), hello = hello?.let { WireJson.parseToJsonElement(it).jsonObject }).startsThreads

    @Test fun `a computer that hasn't answered yet is taken to start threads, until it says it can't`() {
        assertEquals(true, startsThreads(null))
        assertEquals(true, startsThreads("""{"startThread":true}"""))
        assertEquals(false, startsThreads("""{"version":"2.40.0"}"""))
    }
}
