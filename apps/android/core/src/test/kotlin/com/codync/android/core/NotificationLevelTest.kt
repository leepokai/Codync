package com.codync.android.core

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class NotificationLevelTest {
    private fun saved(extra: String) = decodeComputers("""[{"id":"a","name":"Studio","signKey":"k"$extra}]""").single().notificationLevel

    @Test fun `a saved push switch stays off, and an unpicked level is important`() {
        assertEquals(NotificationLevel.Off, saved(""","notifications":false"""))
        assertEquals(NotificationLevel.Important, saved(""","notifications":true"""))
        assertEquals(NotificationLevel.Important, saved(""))
        assertEquals(NotificationLevel.Needed, saved(""","notificationLevel":"needed""""))
    }

    @Test fun `a picked all is saved and read back as all`() {
        val all = decodeComputers("""[{"id":"a","name":"Studio","signKey":"k"}]""").single().copy(notificationLevel = NotificationLevel.All)
        assertEquals(NotificationLevel.All, decodeComputers(Json.encodeToString(listOf(all))).single().notificationLevel)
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
