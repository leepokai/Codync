package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ContextInsightTest {
    @Test fun `a bot carries the slim head from the host`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""
            {"id":"b","name":"Bot","rev":1,"context":{"used":176000,"size":200000},
             "lastTurn":{"at":1,"inputTokens":10,"cachedReadTokens":80,"cachedWriteTokens":10,"outputTokens":4,"cache":"read","hitRate":0.8},
             "cacheTtl":{"warmFor":5,"coldAfter":60,"source":"claude"}}
            """).jsonObject)
        assertEquals(88, bot.context?.percent)
        assertEquals("read", bot.lastTurn?.cache)
        assertEquals(0.8, bot.lastTurn?.hitRate)
        assertEquals(5L, bot.cacheTtl?.warmFor)
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a host older than the head sends none, and one it can't read is none`() {
        val bot = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1}""").jsonObject)
        assertNull(bot.context)
        assertNull(bot.lastTurn)
        assertNull(bot.cacheTtl)
        val unread = HostClient.decode(Json.parseToJsonElement(
            """{"id":"b","name":"Bot","rev":1,"context":"full","lastTurn":"warm","cacheTtl":[]}""").jsonObject)
        assertNull(unread.context)
        assertNull(unread.lastTurn)
        assertNull(unread.cacheTtl)
    }

    @Test fun `a Context sheet decodes the detail the host folds`() {
        val insight = SessionContext.decode(Json.parseToJsonElement("""
            {"occupancy":{"used":10,"size":100},"lastTurn":{"cache":"cold"},"sessionHitRate":0.5,
             "ttl":{"warmFor":null,"coldAfter":null,"source":null},"compactions":2,"snapshotBytes":40,
             "rebasePending":true,"cache":"cold",
             "series":[{"at":1,"used":10,"size":100}],
             "events":[{"at":2,"kind":"compaction","usedBefore":80,"sizeBefore":100,"usedAfter":10,"sizeAfter":100}],
             "files":[{"path":"a.rs","read":1,"written":0,"searched":0,"added":0,"removed":0,"incomplete":false}],
             "commands":[{"title":"ls","status":"completed","command":"ls","durationMs":12,"incomplete":false,"at":3}],
             "family":[{"id":"b","kind":"chat","name":"Ada","context":{"used":10,"size":100}}]}
            """))
        assertEquals(10, insight.occupancy?.percent)
        assertEquals("Cache cold", insight.lastTurn?.cacheLine)
        assertEquals(1, insight.series.size)
        assertEquals("compaction", insight.events.first().kind)
        assertEquals("a.rs", insight.files.first().path)
        assertEquals(12L, insight.commands.first().durationMs)
        assertEquals("Ada", insight.family.first().name)
        assertTrue(insight.rebasePending)
    }

    @Test fun `usage totals decode a day without billed input`() {
        val insight = UsageInsight.decode(Json.parseToJsonElement("""
            {"days":7,"turns":2,"knownTurns":2,"cachedReadTokens":80,"cachedWriteTokens":10,"inputTokens":10,
             "outputTokens":4,"billedInput":100,"hitRate":0.8,
             "byDay":[{"day":1,"turns":2,"cachedReadTokens":80,"cachedWriteTokens":10,"inputTokens":10,"outputTokens":4}]}
            """))
        assertEquals(0.8, insight.hitRate)
        assertEquals(100L, insight.byDay.first().billedInput)
        assertEquals("100", insight.billedLine)
    }

    @Test fun `a Context sheet missing fields still opens`() {
        val insight = SessionContext.decode(Json.parseToJsonElement("""{}"""))
        assertNull(insight.occupancy)
        assertEquals("none", insight.cache)
        assertTrue(insight.series.isEmpty())
        assertEquals(false, insight.rebasePending)
    }
}
