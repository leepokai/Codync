package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.BotConversation
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When a link's hello reads the whole roster again (issue #1391). */
class RosterRefreshTest {
    @Test fun `a stale mirror, an empty one or one with only conversations reads the roster again`() {
        val conversation = Bot("conversation", kind = "group", conversation = BotConversation())
        assertTrue(needsRoster(stale = true, bots = listOf(Bot("bot", "Bot"))))
        assertTrue(needsRoster(stale = false, bots = emptyList()))
        assertTrue(needsRoster(stale = false, bots = listOf(conversation)))
        // A hidden bot keeps the Bots list from reading "No bots yet", while the plain box never shows.
        assertFalse(needsRoster(stale = false, bots = listOf(Bot("hidden", "Hidden", hidden = true))))
        assertTrue(needsRoster(stale = false, bots = listOf(Bot("plain", "Plain", hidden = true, plain = true))))
        assertFalse(needsRoster(stale = false, bots = listOf(Bot("bot", "Bot"))))
    }
}
