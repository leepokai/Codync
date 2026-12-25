package com.codync.android.core

import org.junit.Assert.*
import org.junit.Test

class PushAlertTest {
    private fun face(id: String, kind: String = "agent", members: List<String> = emptyList()) =
        """{"id":"$id","kind":"$kind","members":${members.joinToString(",", "[", "]") { "\"$it\"" }},"name":"${id.uppercase()}","avatarColor":"green","avatarShape":"hex"}"""

    @Test fun `a bot's alert names the bot as the sender`() {
        val alert = PushAlert.decode("""{"title":"Reviewer","subtitle":"Task complete","body":"All tests pass","faces":[${face("rev")}]}""")
        assertEquals("Task complete", alert.subtitle)
        val conversation = requireNotNull(alert.conversation("rev"))
        assertEquals("REV", conversation.chat.name)
        assertEquals("hex", conversation.chat.avatarShape)
        assertNull(conversation.speaker)
    }

    @Test fun `an alert says Codync's own words in the app's language and a bot's as it wrote them`() {
        val chinese = mapOf("Task complete" to "任務完成", "Finished." to "已完成。", "Builder needs you" to "Builder 需要你")
        fun shown(text: String) = PushAlert.decode(text).shown { chinese[it] ?: it }.let { listOf(it.title, it.subtitle, it.body) }
        assertEquals(listOf("Builder", "任務完成", "已完成。"),
            shown("""{"title":"Builder","subtitle":"Task complete","body":"Finished.","ours":["body"]}"""))
        assertEquals(listOf("Builder 需要你", null, "Finished."), shown("""{"title":"Builder needs you","body":"Finished.","ours":["title"]}"""))
        assertEquals("Finished.", shown("""{"title":"Builder","body":"Finished."}""").last())
    }

    @Test fun `a group's alert takes its speaker from from and its members from the faces`() {
        val alert = PushAlert.decode("""{"title":"B · G","subtitle":"Task complete","body":"Done","from":"b",
            "faces":[${face("g", "group", listOf("a", "b", "gone"))},${face("a")},${face("b")}]}""")
        val conversation = requireNotNull(alert.conversation("g"))
        assertEquals(listOf("a", "b"), conversation.members.map { it.id })
        assertEquals("b", conversation.speaker?.id)
        assertNull(PushAlert.decode("""{"title":"G","body":"x","faces":[${face("g", "group", listOf("a"))}]}""").conversation("g")?.speaker)
    }

    @Test fun `an alert without its chat's face stays plain and long text is bounded`() {
        val alert = PushAlert.decode("""{"title":"${"t".repeat(200)}","body":"${"b".repeat(600)}","unknown":1}""")
        assertNull(alert.conversation("rev"))
        assertNull(alert.subtitle)
        assertEquals(120, alert.title.length)
        assertEquals(400, alert.body.length)
    }
}
