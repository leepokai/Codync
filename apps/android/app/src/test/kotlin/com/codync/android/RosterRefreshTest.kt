package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.BotConversation
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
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

    @Test fun `a computer's first bots are waited for only while it answers`() {
        val connecting = AppState(Computer("mac", "mac", "Mac"))
        val ready = LinkState.Ready(HostRoute.Direct)
        assertTrue("nothing is known of a computer just opened", connecting.awaitsBots)
        assertTrue(connecting.showing(ready).awaitsBots)
        assertFalse("it has none", connecting.showing(ready).copy(rosterLoaded = true).awaitsBots)
        assertFalse("bots kept from an earlier launch show at once", connecting.copy(bots = listOf(Bot("bot", "Bot"))).awaitsBots)
        for (link in listOf(LinkState.ComputerOffline(null), LinkState.Failed("Your access was revoked.", 403), LinkState.Failed("Update Codync to keep using it.", 426))) {
            val failed = connecting.showing(link)
            assertFalse(failed.awaitsBots)
            // Nor while it is tried again: the list would come and go with every attempt.
            assertFalse(failed.showing(LinkState.Connecting).awaitsBots)
            assertTrue("it answered: its bots are on their way", failed.showing(ready).awaitsBots)
        }
    }

    /** What counts as the bug of a list that didn't wait (`bot_list_empty_early`), however it came to say so. */
    @Test fun `No bots yet was too early only when a bot the list shows was there by then`() {
        val said = 1_000_000L
        val old = Bot("old", "Old", createdAt = 1)
        assertTrue(listedEmptyEarly(said, listOf(old)))
        assertFalse("the list never said so", listedEmptyEarly(null, listOf(old)))
        assertFalse("the first bot, made since", listedEmptyEarly(said, listOf(old.copy(createdAt = said + 1))))
        assertFalse("the computer's clock is a little behind", listedEmptyEarly(said, listOf(old.copy(createdAt = said - 5_000))))
        assertFalse("no row of the list", listedEmptyEarly(said, listOf(old.copy(kind = "group", conversation = BotConversation()))))
        assertEquals("bot_list_empty_early", AnalyticsEvent.BotListEmptyEarly.name)
    }

    @Test fun `a mirror that started over in the stream says why and when`() {
        assertEquals("""{"cause":"host_rewound","during":"stream"}""",
            JsonObject(AnalyticsEvent.MirrorStartedOver(MirrorReset.HostRewound, MirrorResetMoment.Stream).properties).toString())
        assertEquals("mirror_started_over", AnalyticsEvent.MirrorStartedOver(MirrorReset.OtherHost, MirrorResetMoment.Connect).name)
    }
}
