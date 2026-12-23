package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.BotConversation
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When a link reads the whole roster because the Bots list would show none (#1391). */
class RosterRefreshTest {
    @Test fun `an empty mirror, or one holding only conversations, shows no bots`() {
        assertTrue(showsNoBots(emptyList()))
        assertTrue(showsNoBots(listOf(Bot("conversation", kind = "group", conversation = BotConversation()))))
        assertTrue("the plain box never shows", showsNoBots(listOf(Bot("plain", "Plain", hidden = true, plain = true))))
        assertFalse(showsNoBots(listOf(Bot("bot", "Bot"))))
        assertFalse("a hidden bot keeps the list from reading No bots yet", showsNoBots(listOf(Bot("hidden", "Hidden", hidden = true))))
    }

    @Test fun `a mirror that started over in the stream says why and when`() {
        assertEquals("""{"cause":"host_rewound","during":"stream"}""",
            JsonObject(AnalyticsEvent.MirrorStartedOver(MirrorReset.HostRewound, MirrorResetMoment.Stream).properties).toString())
        assertEquals("mirror_started_over", AnalyticsEvent.MirrorStartedOver(MirrorReset.OtherHost, MirrorResetMoment.Connect).name)
    }
}
