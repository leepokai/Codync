package com.codync.android.core

import java.io.IOException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class RosterSnapshotTimeoutTest {
    private fun header(rev: Long) = buildJsonObject { put("type", "hello"); put("rev", rev) }
    private fun entry(rev: Long) = buildJsonObject { put("type", "entry"); put("rev", rev) }
    private fun bot(id: String, rev: Long) = buildJsonObject {
        put("type", "bot"); put("rev", rev)
        put("bot", buildJsonObject { put("id", id); put("name", id); put("rev", rev) })
    }

    @Test fun `a slow link that keeps sending finishes the roster past twenty seconds`() = runTest {
        // A long catch-up on a slow link: an event a second for a minute, the bot last.
        val stream = flow {
            emit(header(60))
            for (rev in 1L..59L) { delay(1_000); emit(entry(rev)) }
            delay(1_000); emit(bot("late", 60))
        }
        assertEquals(listOf("late"), rosterSnapshot(stream).map { it.id })
    }

    @Test fun `a link that stops sending fails instead of waiting forever`() {
        assertThrows(IOException::class.java) {
            runTest { rosterSnapshot(flow { emit(header(8)); emit(entry(1)); awaitCancellation() }) }
        }
    }
}
