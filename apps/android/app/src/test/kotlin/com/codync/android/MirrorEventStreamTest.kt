package com.codync.android

import com.codync.android.core.MirrorEvent
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.asFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class MirrorEventStreamTest {
    @Test fun replayIsReadyOnlyOnceItsLastWireEventIsApplied() = runBlocking {
        val wire = Channel<JsonObject>()
        val applied = Channel<Unit>(Channel.UNLIMITED)
        var caughtUp = 0
        var batches = 0
        val reader = launch {
            collectMirrorEvents(wire.receiveAsFlow(), {
                if (it.text("type") == "skip") null else MirrorEvent.decode(it)
            }, caughtUp = { caughtUp++ }) {
                assertEquals(if (batches++ >= 3) 1 else 0, caughtUp)
                applied.trySend(Unit).getOrThrow()
                false
            }
        }
        try {
            withTimeout(5_000) {
                wire.send(buildJsonObject { put("type", "hello"); put("hostId", "host"); put("rev", 40L); put("catchUp", 2) })
                applied.receive()
                assertEquals(0, caughtUp)
                repeat(3) { index ->
                    wire.send(buildJsonObject { put("type", "skip") })
                    applied.receive()
                    assertEquals(if (index == 0) 0 else 1, caughtUp)
                }
            }
        } finally {
            reader.cancelAndJoin()
        }
    }

    @Test fun aRestoredMirrorReopensFromZeroBeforeApplyingBufferedUpdates() = runBlocking {
        fun bot(id: String, rev: Long) = buildJsonObject {
            put("type", "bot")
            putJsonObject("bot") { put("id", id); put("name", id); put("rev", rev) }
        }
        var cursor = 130L
        val roster = mutableSetOf("removed by restore")
        val requests = mutableListOf<Long>()
        repeat(2) { attempt ->
            requests.add(cursor)
            val events = buildList {
                add(buildJsonObject { put("type", "hello"); put("hostId", "host"); put("rev", 120L + attempt) })
                if (cursor == 0L) add(bot("from backup", 100))
                add(bot("live", 121))
                add(buildJsonObject { put("type", "resync") })
            }
            collectMirrorEvents(events.asFlow(), MirrorEvent.Companion::decode) { batch ->
                val rewound = batch.filterIsInstance<MirrorEvent.Hello>().any { it.rev < cursor }
                if (rewound) {
                    roster.clear()
                    cursor = 0
                }
                for (update in batch.filterIsInstance<MirrorEvent.BotChanged>()) {
                    roster.add(update.bot.id)
                    cursor = maxOf(cursor, update.bot.rev)
                }
                rewound
            }
        }
        assertEquals(listOf(130L, 0L), requests)
        assertEquals(setOf("from backup", "live"), roster)
    }
}
