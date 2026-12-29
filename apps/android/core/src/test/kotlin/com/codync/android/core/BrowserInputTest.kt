package com.codync.android.core

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class BrowserInputTest {
    private val sent = mutableListOf<BrowserInput>()
    private val page = ScreenSize(1000.0, 500.0)
    /** The page at half its size. */
    private val control = ScreenControl { event: JsonObject -> sent += BrowserInput.of(event, page, 0.5) }.apply {
        mode = TouchMode.Direct
        setDisplay(page)
        setViewSize(ScreenSize(500.0, 250.0))
    }

    @Test fun `a tap presses and lifts where the finger was, as a part of the page`() {
        control.tap(ScreenPoint(125.0, 125.0), 0)
        assertEquals(listOf(BrowserInput.Pointer("down", 0.25, 0.5, "left", 1), BrowserInput.Pointer("up", 0.25, 0.5, "left", 1)), sent)
        assertEquals("""{"type":"pointer","phase":"down","x":0.25,"y":0.5,"button":"left","count":1}""", WireJson.encodeToString(sent.first()))
    }

    @Test fun `scrolling follows the finger, over what it is on, however small the picture is`() {
        control.onePan(ScreenPoint(0.0, -30.0), 0.0, ScreenPoint(50.0, 50.0))
        assertEquals(listOf(BrowserInput.Scroll(0.1, 0.2, -0.0, 60.0)), sent)
    }

    @Test fun `keys go by the page's names, and shortcuts of the computer don't reach it`() {
        control.pressKey("return")
        control.pressKey("tab", listOf("shift"))
        control.pressKey("a", listOf("cmd"))
        control.pressKey("q", listOf("cmd"))
        control.typed("hé")
        assertEquals(listOf(BrowserInput.Key("Enter", false), BrowserInput.Key("Tab", true), BrowserInput.SelectAll, BrowserInput.Text("hé")), sent)
        assertEquals("""{"type":"selectAll"}""", WireJson.encodeToString<BrowserInput>(BrowserInput.SelectAll))
        assertEquals("""{"type":"dialog","accept":true}""", WireJson.encodeToString<BrowserInput>(BrowserInput.Dialog(true)))
    }

    @Test fun `a slow connection gets the last drag and the whole scroll`() {
        fun drag(x: Double) = BrowserInput.Pointer("drag", x, 0.0, "left", 1)
        fun scroll(dy: Double) = BrowserInput.Scroll(0.0, 0.0, 0.0, dy)
        val done = listOf(drag(0.1), drag(0.2), scroll(5.0), scroll(7.0), BrowserInput.Text("a"), BrowserInput.Text("b"))
        assertEquals(listOf(drag(0.2), scroll(12.0), BrowserInput.Text("a"), BrowserInput.Text("b")), done.fold(emptyList(), BrowserInput::queued))
    }
}
