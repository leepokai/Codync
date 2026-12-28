package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.WireJson
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** *Show bot threads' status* is the computer's, for every device of the account (docs/design/notification-dots.md). */
class BotThreadStatusTest {
    private fun hello(text: String) = WireJson.parseToJsonElement(text).jsonObject

    @Test fun offByDefaultAndAnOlderHostHidesNothing() {
        assertEquals(false, botThreadStatus(hello("""{"botThreadStatus":false}""")))
        assertEquals(false, showsBotThreadStatus(hello("""{"botThreadStatus":false}""")))
        // A host before the switch: no switch to offer, and its threads show as before.
        assertNull(botThreadStatus(hello("""{"version":"2.56.0"}""")))
        assertEquals(true, showsBotThreadStatus(hello("""{"version":"2.56.0"}""")))
        assertEquals("hidden until its hello says", false, showsBotThreadStatus(null))
    }

    @Test fun beforeItsHelloTheMirrorsCopySays() {
        // The Threads list opens in its last order: a bot-started thread that needs the user stays under Needs you.
        assertEquals(true, AppState(Computer("fixture", "Studio", "fixture"), cachedBotThreadStatus = true).showsBotThreadStatus)
        val switchedOff = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"botThreadStatus":false}"""), cachedBotThreadStatus = true)
        assertEquals("the hello wins once it comes", false, switchedOff.showsBotThreadStatus)
    }

    @Test fun theMirrorKeepsTheSwitchOnlyOnceKnown() {
        assertNull("unknown stays unknown", AppState(Computer("fixture", "Studio", "fixture")).knownBotThreadStatus)
        assertEquals(true, AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"version":"2.40.0"}""")).knownBotThreadStatus)
    }

    @Test fun theListMovesOnOpenForTheseCauses() {
        assertEquals(ThreadListMove.StatusWithoutCopy, ThreadListMove.status(shown = false, cached = null, now = true))
        assertEquals(ThreadListMove.StatusSwitched, ThreadListMove.status(shown = false, cached = false, now = true))
        assertNull("opened in the computer's order", ThreadListMove.status(shown = true, cached = true, now = true))
        assertEquals(ThreadListMove.OlderWithoutCopy, ThreadListMove.older(opening = true, listed = false, paged = true))
        assertNull("the copy listed them already", ThreadListMove.older(opening = true, listed = true, paged = true))
        assertNull("only the first page since launch", ThreadListMove.older(opening = false, listed = false, paged = true))
        assertNull("nothing to grow by", ThreadListMove.older(opening = true, listed = false, paged = false))
    }

    @Test fun anotherDevicesSwitchShowsHere() {
        val state = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"botThreadStatus":false}"""))
        assertEquals(true, showsBotThreadStatus(state.withBotThreadStatus(true).hello))
        assertEquals(false, showsBotThreadStatus(state.withBotThreadStatus(true).withBotThreadStatus(false).hello))
        val unready = AppState(Computer("fixture", "Studio", "fixture"))
        assertEquals("nothing to change before hello", unready, unready.withBotThreadStatus(true))
    }
}
