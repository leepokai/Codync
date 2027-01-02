package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.VersionRefusal
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which chat the Bots tab shows: where none was chosen yet (iOS `FirstBotTests`), once its bot is gone, and as others open. */
class BotsTabChatsTest {
    private val shown = listOf("first", "second")
    private val offline = LinkState.ComputerOffline(null)

    /** A computer at revision 5: [done] once it has sent all this phone hadn't, its bots first. */
    private fun computer(id: String, vararg bots: Bot, done: Boolean = true, link: LinkState = LinkState.Ready(HostRoute.Direct)) = AppState(Computer(id, id, id),
        loading = false, bots = bots.toList(), rosterLoaded = done, mirrorRevision = if (done) 5 else 2, hello = buildJsonObject { put("rev", 5) }, connection = link, actualConnection = link)

    @Test fun itIsTheListsFirstWhicheverComputerIsDoneFirst() {
        val second = computer("second", Bot("mini"))
        val early = listOf(computer("first", done = false), second)
        assertNull("the first computer still sends its bots", early.firstBot(shown))
        assertTrue(early.waitsForBots(null, shown))
        assertEquals("nor is one waited for that the list leaves out", ShownChat("second", "mini"), early.firstBot(listOf("second")))
        assertFalse(early.waitsForBots(null, listOf("second")))
        val first = computer("first", Bot("old", lastAt = 1), Bot("new", lastAt = 2))
        assertEquals(ShownChat("first", "new"), listOf(first, second).firstBot(shown))
        val mini = listOf("second/mini", "first/new", "first/old")
        assertEquals("as one list, another computer's bot can lead it", ShownChat("second", "mini"), listOf(first, second).firstBot(shown, mini))
        assertEquals(ShownChat("first", "new"), listOf(first, second).firstBot(shown, emptyList()))
        // A pinned bot stands above the other computers' too.
        assertEquals(ShownChat("second", "mini"), listOf(first, computer("second", Bot("mini", pinned = true))).firstBot(shown))
        assertEquals("every bot hidden", ShownChat("second", "away"), listOf(computer("first"), computer("second", Bot("away", hidden = true))).firstBot(shown))
    }

    @Test fun aComputerThatDoesntAnswerIsntWaitedFor() {
        for (link in listOf(offline, LinkState.Failed("Your access was revoked.", 403), LinkState.Failed("Update Codync to keep using it.", 426))) {
            val failed = computer("first", done = false, link = LinkState.Connecting).showing(link)
            // Nor while it is tried again: the page would come and go with every attempt.
            for (first in listOf(failed, failed.showing(LinkState.Connecting))) {
                val states = listOf(first, computer("second", Bot("mini")))
                assertEquals(ShownChat("second", "mini"), states.firstBot(shown))
                assertFalse(states.waitsForBots(null, shown))
            }
            val back = failed.showing(LinkState.Ready(HostRoute.Direct))
            assertTrue("it answered: its bots are on their way", listOf(back).waitsForBots(null, shown))
        }
    }

    @Test fun botsKeptFromAnEarlierLaunchAreEnough() {
        // Neither computer has said anything to this launch.
        val states = shown.map { computer(it, Bot("kept"), done = false, link = LinkState.Connecting) }
        assertEquals(ShownChat("first", "kept"), states.firstBot(shown))
    }

    @Test fun aBotIsGoneOnceItsComputerHasSaidAllOrCantSayAnything() {
        val own = ShownChat("first", "mine")
        assertFalse(listOf(computer("first", Bot("mine"), link = offline)).isGone(own))
        val syncing = listOf(computer("first", Bot("other"), done = false))
        assertFalse("its computer may yet send it", syncing.isGone(own))
        assertTrue(syncing.waitsForBots(own, shown))
        for (states in listOf(listOf(computer("first", Bot("other"))), listOf(computer("first", Bot("mine", deleted = true))),
            listOf(computer("first", done = false, link = offline)), listOf(computer("second", Bot("mine"))))) assertTrue(states.isGone(own))
    }

    @Test fun aChatSaysWhichOtherComputersNeedAnUpdateAndOnceThatThisAppDoes() {
        val old = computer("first", link = LinkState.Failed("Update Codync on that computer.", 426, VersionRefusal(null, null)))
        val refused = LinkState.Failed("Update Codync to keep using it.", 426)
        val newer = listOf(computer("second", link = refused), computer("third", link = refused))
        val all = listOf("first", "second", "third", "fourth")
        val told = { states: List<AppState>, shown: List<String>, own: String? -> states.outdated(shown, own).map { it.computer.id } }
        val states = listOf(old) + newer + computer("fourth")
        assertEquals("no chat says any of it", listOf("first", "second", "third"), told(states, all, null))
        assertEquals(listOf("first", "second", "third"), told(states, all, "fourth"))
        assertEquals("the box's place has its own", listOf("second", "third"), told(states, all, "first"))
        assertEquals("the box's place has this app's", listOf("first"), told(states, all, "second"))
        assertEquals("the list leaves the first out", listOf("second", "third"), told(states, listOf("second", "third", "fourth"), "fourth"))
    }

    @Test fun aChatTakesTheTabOrStandsOverTheOneThereAndIsGoneBackToWhereItIsAlready() {
        val own = ShownChat("first", "lead", opening = 2)
        val talk = ShownChat("first", "talk")
        assertEquals(listOf(ShownChat("second", "mini")), listOf(own, talk).opening(ShownChat("second", "mini"), over = false))
        assertEquals(listOf(own, talk), listOf(own).opening(talk, over = true))
        assertEquals(listOf(own), listOf(own, talk).opening(ShownChat("first", "lead"), over = true))
        assertEquals("talk", listOf(own, talk).frontOn("first"))
        assertNull(listOf(own, talk).frontOn("second"))
    }
}
