package com.codync.android.core

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class IdleCompactionTest {
    /** Codex's: sure for half an hour, surely gone after a day. */
    private val advice = """, "idleCompactionAdvice": {
        "time": {"text": "25 minutes", "reason": "GPT keeps its cache for at least 30 minutes.", "past": [{"minutes": 31, "note": "Maybe"}, {"minutes": 1440, "note": "Gone"}]},
        "size": {"tokens": 100000, "reason": "Pays off", "under": {"tokens": 100000, "note": "Too small"}},
        "minutes": {"min": 5, "max": 1440, "presets": [30, 60, 120]}}"""
    private fun bot(fields: String): Bot = WireJson.decodeFromString("""{"id": "b", "name": "B", "idleCompaction": true $fields}""")
    private val english: (String) -> String = { it }

    @Test fun `a bot reads its own time and size, present, null or absent`() {
        val own = bot("""$advice, "idleCompactionAfter": 120, "idleCompactionSize": 200000""")
        assertEquals(120 to 200_000L, own.idleCompactionAfter to own.idleCompactionSize)
        assertEquals(IdleAdvice.Minutes(5, 1440, listOf(30, 60, 120)), own.idleCompactionAdvice?.minutes)
        val recommended = bot("""$advice, "idleCompactionAfter": null, "idleCompactionSize": null""")
        assertEquals(null to null, recommended.idleCompactionAfter to recommended.idleCompactionSize)
        assertNull("a host without them", bot("").idleCompactionAdvice)
    }

    @Test fun `a draft sends the user's own, the recommended ones as null, and nothing to a host without them`() {
        val own = bot("""$advice, "idleCompactionAfter": 120""")
        assertEquals(JsonPrimitive(120), BotDraft.from(own).body(own)["idleCompactionAfter"])
        assertEquals(JsonNull, BotDraft.from(own).body(own)["idleCompactionSize"])
        val changed = BotDraft.from(own).copy(idleCompactionAfter = null, idleCompactionSize = 90_000).body(own)
        assertEquals(JsonNull to JsonPrimitive(90_000L), changed["idleCompactionAfter"] to changed["idleCompactionSize"])
        for (saved in listOf(bot(""), null)) {
            val body = (saved?.let { BotDraft.from(it) } ?: BotDraft(name = "New")).body(saved)
            assertFalse("idleCompactionAfter" in body || "idleCompactionSize" in body)
        }
    }

    @Test fun `a change made elsewhere comes through unless this form changed it too`() {
        val base = BotDraft.from(bot("""$advice, "idleCompactionAfter": 120, "idleCompactionSize": 200000"""))
        val fresh = BotDraft.from(bot("""$advice, "idleCompactionAfter": 240"""))
        val merged = base.copy(idleCompactionSize = 90_000).rebased(base, fresh)
        assertEquals(240 to 90_000L, merged.idleCompactionAfter to merged.idleCompactionSize)
    }

    @Test fun `a choice says its number and what it costs`() {
        val advice = bot(advice).idleCompactionAdvice!!
        assertEquals("Recommended · 25 minutes", advice.timeText(null, english))
        assertEquals("Recommended · 100K", advice.sizeText(null, english))
        assertEquals("the last cost a time reaches", listOf("30 minutes", "31 minutes · Maybe", "1439 minutes · Maybe", "24 hours · Gone"),
            listOf(30, 31, 1439, 1440).map { advice.timeText(it, english) })
        assertEquals(listOf("90K · Too small", "100K"), listOf(90_000L, 100_000L).map { advice.sizeText(it, english) })
        assertEquals(listOf("1 minute", "25 minutes", "1 hour", "90 minutes", "2 hours"), listOf(1, 25, 60, 90, 120).map { IdleAdvice.minutesLabel(it, english) })
        val unknown = advice.copy(size = advice.size.copy(tokens = null))
        assertEquals("while the size it follows waits for the window", "Recommended", unknown.sizeText(null, english))
        val chinese = mapOf("Recommended · {value}" to "建議 · {value}", "25 minutes" to "25 分鐘", "{count} hours" to "{count} 小時", "Gone" to "過期")
        assertEquals("translated, then filled", listOf("建議 · 25 分鐘", "24 小時 · 過期"), listOf(null, 1440).map { advice.timeText(it) { text -> chinese[text] ?: text } })
    }

    @Test fun `a typed time is held to what the host takes`() {
        val minutes = IdleAdvice.Minutes(5, 1440)
        assertEquals(listOf(45, 45, 5, 1440), listOf("45", " 45.4 ", "1", "9999").map { minutes.typed(it) })
        for (bad in listOf("0", "-5", "an hour", "", "1e300", "NaN")) assertNull(bad, minutes.typed(bad))
    }
}
