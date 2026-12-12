package com.codync.android.core

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class NotificationLevelTest {
    private fun saved(extra: String) = decodeComputers("""[{"id":"a","name":"Studio","signKey":"k"$extra}]""").single().notificationLevel

    @Test fun `a saved push switch stays off, and on hears everything`() {
        assertEquals(NotificationLevel.Off, saved(""","notifications":false"""))
        assertEquals(NotificationLevel.All, saved(""","notifications":true"""))
        assertEquals(NotificationLevel.All, saved(""))
        assertEquals(NotificationLevel.Needed, saved(""","notificationLevel":"needed""""))
    }

    @Test fun `only off and all fit a switch, so a picked level keeps its menu`() {
        assertEquals(listOf(NotificationLevel.Off, NotificationLevel.All), NotificationLevel.entries.filter { it.fitsSwitch })
    }

    @Test fun `a bot's level is sent, and null clears it on a saved bot`() {
        val bot = Bot("bot", "Scout", notificationLevel = "important", rev = 1)
        val draft = BotDraft.from(bot)
        assertEquals(JsonPrimitive("important"), draft.body(bot)["notificationLevel"])
        assertEquals(JsonNull, draft.copy(notificationLevel = null).body(bot)["notificationLevel"])
        assertFalse("notificationLevel" in BotDraft(name = "New").body(null))
    }
}
