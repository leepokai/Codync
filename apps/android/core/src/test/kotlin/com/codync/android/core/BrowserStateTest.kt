package com.codync.android.core

import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserStateTest {
    private fun browser(json: String) = BrowserState.decode(WireJson.parseToJsonElement(json))
    private val same = { text: String -> text }

    @Test fun `the switch says what turning it on brings, and why it can't be`() {
        assertTrue("230 MB" in browser("""{"supported":true,"setup":{"state":"missing"}}""")!!.note(same))
        assertFalse("230 MB" in browser("""{"supported":true,"setup":{"state":"ready"}}""")!!.note(same))
        assertEquals("There's no browser for this kind of computer.", browser("""{"supported":false,"setup":{"state":"missing"}}""")!!.note(same))
        assertNull("one this app can't read", browser("""{"later":1}"""))
    }

    @Test fun `its download shows how far it is, and why it failed`() {
        assertEquals(43, browser("""{"supported":true,"setup":{"state":"downloading","percent":43}}""")!!.downloading)
        val failed = browser("""{"supported":true,"setup":{"state":"failed","reason":"diskFull","text":"Full."}}""")!!
        assertEquals("Full.", failed.failure)
        assertNull(failed.downloading)
    }

    @Test fun `the capsule says where the bot is, and who has the browser or is asked for`() {
        fun open(rest: String) = browser("""{"supported":true,"setup":{"state":"ready"},"open":[{"botId":"b",$rest}]}""")!!.open.single()
        assertEquals("example.com", open(""""site":"example.com","control":"bot","asks":false""").label(same))
        assertEquals("example.com · Needs you", open(""""site":"example.com","control":"bot","asks":true""").label(same))
        assertEquals("Blank page · You have it", open(""""site":null,"control":"user","asks":true""").label(same))
    }

    @Test fun `the view says who has the browser, also when the user took it over in another conversation`() {
        assertEquals("Pilot is using it. Take over to click and type.", BrowserState.controlNote("bot", "Pilot", same))
        assertEquals("You have it. Pilot waits until you hand it back.", BrowserState.controlNote("user", "Pilot", same))
        assertEquals("Pilot is controlled elsewhere. Hand back there first or wait five minutes after leaving.", BrowserState.controlNote("elsewhere", "Pilot", same))
    }

    @Test fun `a frame brings the page's picture and its question`() {
        val frame = WireJson.decodeFromString<BrowserFrame>("""{"open":true,"number":1798388104127,"control":"user","url":"https://a.b/","dialog":{"kind":"confirm","text":"Sure?"},"picture":{"jpeg":"AAEC","width":1280,"height":720}}""")
        assertEquals("Sure?", frame.dialog?.text)
        assertEquals(1280.0, frame.picture!!.width, 0.0)
        assertFalse(WireJson.decodeFromString<BrowserFrame>("""{"open":false}""").open)
    }

    @Test fun `a browser event is heard, and one this app can't read is passed over`() {
        fun event(json: String) = MirrorEvent.decode(WireJson.parseToJsonElement(json).jsonObject)
        val ready = """{"supported":true,"setup":{"state":"ready"}}"""
        assertEquals(MirrorEvent.Browser(browser(ready)!!), event("""{"type":"browser","browser":$ready}"""))
        assertEquals(MirrorEvent.Ignored, event("""{"type":"browser","browser":{"later":1}}"""))
    }
}
