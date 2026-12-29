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

    @Test fun `a takeover request belongs to its thread even on a blank page`() {
        val state = browser("""{"supported":true,"setup":{"state":"ready"},"open":[{"botId":"thread","site":null,"control":"bot","asks":true}]}""")!!
        assertEquals("thread", state.open.single().botId)
        assertTrue(state.open.single().asks)
    }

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

    @Test fun `a browser event is heard, and one this app can't read is passed over`() {
        fun event(json: String) = MirrorEvent.decode(WireJson.parseToJsonElement(json).jsonObject)
        val ready = """{"supported":true,"setup":{"state":"ready"}}"""
        assertEquals(MirrorEvent.Browser(browser(ready)!!), event("""{"type":"browser","browser":$ready}"""))
        assertEquals(MirrorEvent.Ignored, event("""{"type":"browser","browser":{"later":1}}"""))
    }
}
