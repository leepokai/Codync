package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class LimitsTest {
    private fun bot(fields: String = "") = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1$fields}""").jsonObject)
    private val limits = ""","limits":{"waitingTasks":{"on":false,"at":20},"groupRounds":{"on":true,"at":3},"newer":{"on":false,"at":1}}"""

    @Test fun `limits read from a host that has them, none from one that hasn't, and none are sent then`() {
        assertNull(bot().limits)
        assertFalse("limits" in BotDraft.from(bot()).body())
        val read = bot(limits).limits!!
        assertEquals(Limit(false, 20), read["waitingTasks"])
        assertEquals(Limit(true, 3), read["groupRounds"])
        assertEquals(3, read.size)
        assertEquals(Json.parseToJsonElement("""{"on":true,"at":3}"""), BotDraft.from(bot(limits)).body().getValue("limits").jsonObject["groupRounds"])
        assertEquals(listOf("waitingTasks"), WORK_LIMITS.map { it.key }.filter { it in read })
    }

    @Test fun `a limit changed here keeps one changed elsewhere`() {
        val base = BotDraft.from(bot(limits))
        val mine = base.copy(limits = base.limits!! + ("waitingTasks" to Limit(true, 25)))
        val fresh = BotDraft.from(bot(""","limits":{"waitingTasks":{"on":false,"at":20},"groupRounds":{"on":false,"at":5}}"""))
        val saved = mine.rebased(base, fresh).limits!!
        assertEquals(Limit(true, 25), saved["waitingTasks"])
        assertEquals(Limit(false, 5), saved["groupRounds"])
    }

    @Test fun `a group sends its limits, and every scale holds its default`() {
        val group = bot(""","kind":"group","members":["m"]$limits""")
        val member = bot().copy(id = "m")
        val body = GroupDraft.from(group).body(listOf(member))
        assertEquals(Json.parseToJsonElement("""{"on":true,"at":3}"""), body.getValue("limits").jsonObject["groupRounds"])
        for (spec in NEAR_LIMIT_LIMITS + WORK_LIMITS + GROUP_LIMITS + SESSION_WAKES)
            assert(spec.default in spec.min..spec.max && spec.default % spec.step == 0 && spec.min % spec.step == 0) { spec.key }
        assertEquals("After", WORK_LIMITS.single { it.key == "approvalWait" }.label)
        assertEquals("Every", WORK_LIMITS.single { it.key == "watchdogWakes" }.label)
        assertNull(NetworkView.decode(Json.parseToJsonElement("{}")).sessionWakes)
        assertEquals(Limit(false, 12), NetworkView.decode(Json.parseToJsonElement("""{"sessionWakes":{"on":false,"at":12}}""")).sessionWakes)
    }
}
