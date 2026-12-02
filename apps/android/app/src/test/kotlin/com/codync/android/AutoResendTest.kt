package com.codync.android

import com.codync.android.core.Computer
import com.codync.android.core.MirrorEvent
import com.codync.android.core.WireJson
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** *Resend when the limit resets* is the computer's (docs/features/agent-fallback.md), and the fallback picks it offers. */
class AutoResendTest {
    private fun hello(text: String) = WireJson.parseToJsonElement(text).jsonObject

    @Test fun theComputerSaysWhetherItResendsAndAnOlderOneHasNoSwitch() {
        assertEquals(true, autoResend(hello("""{"autoResend":true}""")))
        assertNull(autoResend(hello("""{"version":"2.56.0"}""")))
        assertNull(autoResend(null))
    }

    @Test fun anotherDevicesSwitchShowsHere() {
        val state = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"autoResend":true}"""))
        assertEquals(false, autoResend(state.withAutoResend(false).hello))
        val unready = AppState(Computer("fixture", "Studio", "fixture"))
        assertEquals("nothing to change before hello", unready, unready.withAutoResend(false))
        assertEquals(MirrorEvent.AutoResend(false), MirrorEvent.decode(hello("""{"type":"autoResend","enabled":false}""")))
        assertEquals(MirrorEvent.Ignored, MirrorEvent.decode(hello("""{"type":"autoResend"}""")))
    }

    @Test fun picksGoToTheHostOnlyWhereItTakesThem() {
        val state = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"chatModel":true,"threadFollow":true}"""))
        assertTrue(state.picksChatModel && state.followsBot)
        val older = AppState(Computer("fixture", "Studio", "fixture"), hello = hello("""{"version":"2.56.0"}"""))
        assertFalse(older.picksChatModel || older.followsBot)
    }
}
