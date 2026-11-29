package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class BotPauseTest {
    private fun bot(paused: Boolean?) = Bot(id = "b", name = "B", paused = paused)

    /** A settings save must never carry the pause flag the form loaded: another device may have paused the bot
     *  since, and the save of a name or a model would put the loaded value back (iOS `setPaused` sends it alone). */
    @Test fun aSettingsSaveNeverCarriesThePauseFlag() {
        val paused = BotDraft.from(bot(paused = true))
        assertFalse("a paused bot's settings", "paused" in paused.body())
        assertFalse("a rename", "paused" in paused.copy(name = "Renamed").body())
        val running = BotDraft.from(bot(paused = false))
        assertFalse("a resumed bot's settings", "paused" in running.body())
        assertFalse("an older host's bot", "paused" in BotDraft.from(bot(paused = null)).body())
    }

    @Test fun theBotStillCarriesTheFlagTheSwitchReads() {
        assertEquals(true, bot(paused = true).paused)
        assertEquals(false, bot(paused = false).paused)
        assertNull("an older host's bot says nothing about pausing", bot(paused = null).paused)
    }
}
