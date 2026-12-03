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

    @Test fun anotherDevicesSwitchShowsHere() {
        val state = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"botThreadStatus":false}"""))
        assertEquals(true, showsBotThreadStatus(state.withBotThreadStatus(true).hello))
        assertEquals(false, showsBotThreadStatus(state.withBotThreadStatus(true).withBotThreadStatus(false).hello))
        val unready = AppState(Computer("fixture", "Studio", "fixture"))
        assertEquals("nothing to change before hello", unready, unready.withBotThreadStatus(true))
    }
}
