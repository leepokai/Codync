package com.codync.android

import android.view.KeyEvent
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.*
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.resume

class TerminalSurfaceTest {
    @get:Rule val compose = createComposeRule()
    private val ready = AtomicReference<TerminalRenderer>()
    private val created = AtomicReference<TerminalRenderer>()
    private val failures = AtomicInteger()
    private val inputs = CopyOnWriteArrayList<ByteArray>()
    private val sizes = CopyOnWriteArrayList<Pair<Int, Int>>()
    @Volatile private var keyboardIsUp = false

    private fun show(height: State<Int> = mutableStateOf(400), visible: State<Boolean> = mutableStateOf(true)): TerminalRenderer {
        compose.setContent {
            Hosted {
                HearsKeyboard { keyboardIsUp = it }
                if (visible.value) TerminalSurface(Modifier.fillMaxWidth().height(height.value.dp), ready::set,
                    inputs::add, { cols, rows -> sizes.add(cols to rows) }, { failures.incrementAndGet() }, created = created::set)
            }
        }
        compose.waitUntil(15_000) { ready.get() != null || failures.get() != 0 }
        if (failures.get() != 0) fail("Bundled terminal must load: " + script(requireNotNull(created.get()),
            "JSON.stringify({viewport:[innerWidth,innerHeight],main:document.getElementById('terminal').getBoundingClientRect().toJSON(),body:getComputedStyle(document.body).height,html:getComputedStyle(document.documentElement).height,mainPosition:getComputedStyle(document.getElementById('terminal')).position,sheets:Array.from(document.styleSheets,s=>({href:s.href,rules:s.cssRules.length}))})"))
        return requireNotNull(ready.get())
    }

    private fun script(renderer: TerminalRenderer, source: String): JsonElement = runBlocking {
        withContext(Dispatchers.Main) {
            withTimeout(10_000) {
                suspendCancellableCoroutine { reply -> renderer.view.evaluateJavascript(source) { value ->
                    if (reply.isActive) reply.resume(Json.parseToJsonElement(value))
                } }
            }
        }
    }

    private fun write(renderer: TerminalRenderer, bytes: ByteArray) = runBlocking {
        withContext(Dispatchers.Main) { renderer.write(bytes) }
    }

    /** Everything the terminal sent the host, since [awaitTyping] in a test that types. */
    private fun received() = inputs.flatMap { it.toList() }.toByteArray().toString(Charsets.UTF_8)
    private fun receivedBytes() = received().toByteArray().size

    /**
     * Returns once a key typed on the keyboard makes it all the way: the page sees it and its text reaches the host.
     * After WebView takes the focus two things still lose keys, and neither announces its end: the keyboard service
     * changes its input connection (a letter goes to the old one), and the page drops key events until it is first
     * painted (Enter is gone, while the letters, committed as text, arrive).
     * Its own letters are dropped here, once: one sent again later is a bug the tests must see.
     */
    private fun awaitTyping(renderer: TerminalRenderer) {
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        script(renderer, "document.addEventListener('keydown', () => { window.fixtureProbe = true }, true)")
        assertTrue("A typed key must reach the page and the host", pollUntil(30_000) {
            script(renderer, "window.fixtureProbe = false")
            val before = inputs.size
            InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_Z)
            // Long enough that a probe not here by then is lost, not late: a late one would count as the test's own.
            pollUntil(5_000) { inputs.size > before && script(renderer, "window.fixtureProbe").jsonPrimitive.boolean }
        })
        inputs.clear()
    }

    private fun editor(renderer: TerminalRenderer): android.view.inputmethod.InputConnection {
        awaitTyping(renderer)
        val connection = AtomicReference<android.view.inputmethod.InputConnection>()
        compose.waitUntil(5_000) {
            compose.runOnUiThread {
                val info = android.view.inputmethod.EditorInfo()
                val candidate = renderer.view.onCreateInputConnection(info)
                if (candidate != null && info.inputType != android.text.InputType.TYPE_NULL) connection.set(candidate)
            }
            connection.get() != null
        }
        return requireNotNull(connection.get())
    }

    @Test fun ansiAndSplitUtf8RenderAsTextWithoutExecutingOutput() {
        val renderer = show()
        write(renderer, "before\r\u001b[2K\u001b[31mred\u001b[0m\r\n".toByteArray())
        val unicode = "café 🐈\r\n".toByteArray()
        write(renderer, unicode.copyOfRange(0, 4))
        write(renderer, unicode.copyOfRange(4, 8))
        write(renderer, unicode.copyOfRange(8, unicode.size))
        write(renderer, "<script>window.outputExecuted=true</script>".toByteArray())
        val text = script(renderer, "codyncTerminal.text()").jsonPrimitive.content
        assertTrue(text.contains("red\ncafé 🐈"))
        assertFalse(text.contains("before"))
        assertTrue(text.contains("<script>window.outputExecuted=true</script>"))
        assertEquals("undefined", script(renderer, "typeof window.outputExecuted").jsonPrimitive.content)
        assertEquals(0, failures.get())
    }

    @Test fun hardwareKeysReachTheHostInOrderAndTheTerminalFitsAfterResize() {
        val height = mutableStateOf(400)
        val renderer = show(height)
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        compose.runOnIdle { renderer.focus() }
        script(renderer, "window.fixtureKeys = []; for (const type of ['keydown', 'keyup', 'input']) document.addEventListener(type, e => window.fixtureKeys.push([type,e.key,e.keyCode,e.inputType,e.target.value]), true)")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        compose.runOnUiThread {
            renderer.view.context.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
                .hideSoftInputFromWindow(renderer.view.windowToken, 0)
        }
        instrumentation.waitForIdleSync()
        // The IME hide animation ends when the window's insets no longer include the keyboard.
        compose.waitUntil(5_000) { !renderer.view.showsKeyboard() }
        awaitTyping(renderer)
        val keyboard = android.view.InputDevice.getDeviceIds().toList().mapNotNull(android.view.InputDevice::getDevice)
            .firstOrNull { !it.isVirtual && it.keyboardType == android.view.InputDevice.KEYBOARD_TYPE_ALPHABETIC &&
                it.keyCharacterMap.get(KeyEvent.KEYCODE_A, 0) == 'a'.code }
        assertNotNull("The emulator needs an alphabetic hardware keyboard for this gate", keyboard)
        listOf(KeyEvent.KEYCODE_A to 30, KeyEvent.KEYCODE_B to 48, KeyEvent.KEYCODE_C to 46, KeyEvent.KEYCODE_ENTER to 28).forEachIndexed { index, (key, scan) ->
            val time = android.os.SystemClock.uptimeMillis()
            val down = KeyEvent(time, time, KeyEvent.ACTION_DOWN, key, 0, 0, requireNotNull(keyboard).id, scan, KeyEvent.FLAG_FROM_SYSTEM, android.view.InputDevice.SOURCE_KEYBOARD)
            instrumentation.sendKeySync(down); instrumentation.sendKeySync(KeyEvent.changeAction(down, KeyEvent.ACTION_UP))
            instrumentation.waitForIdleSync()
            pollUntil(5_000) { receivedBytes() > index } // Each key sends at least one byte.
        }
        pollUntil(5_000) { receivedBytes() >= 4 }
        if (receivedBytes() < 4) fail("Fixture keyboard events: " + script(renderer, "[window.fixtureKeys, document.activeElement.tagName,document.hasFocus(),document.visibilityState]") + "; received: " + received() + "; native focus: " + renderer.view.hasFocus() + "; window focus: " + renderer.view.hasWindowFocus())
        assertEquals("Fixture keyboard events: " + script(renderer, "window.fixtureKeys"), "abc\r", received())
        compose.waitUntil(5_000) { sizes.isNotEmpty() }
        val originalRows = sizes.last().second
        compose.runOnIdle { height.value = 200 }
        compose.waitUntil(5_000) { sizes.last().second < originalRows }
        assertTrue(sizes.last().first >= 20)
        assertEquals(0, failures.get())
    }

    @Test fun imeCommitSendsUnicodeAndPastedTextAsUtf8() {
        val renderer = show()
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        compose.runOnIdle {
            renderer.focus(showKeyboard = true)
        }
        script(renderer, "codyncTerminal.focus()")
        val active = editor(renderer)
        val committed = CompletableDeferred<Boolean>()
        compose.runOnIdle {
            val handler = active.handler ?: android.os.Handler(android.os.Looper.getMainLooper())
            handler.post { committed.complete(active.commitText("café 🐈", 1)) }
        }
        val delivered = runBlocking { withTimeout(5_000) { committed.await() } }
        assertTrue(delivered)
        pollUntil(5_000) { receivedBytes() >= "café 🐈".toByteArray().size }
        if (receivedBytes() < "café 🐈".toByteArray().size) fail("Fixture IME state: " + script(renderer,
            "[document.activeElement.value,document.hasFocus(),document.visibilityState]") + "; connection: " + active.javaClass.name + "; received: " + receivedBytes())
        assertEquals("café 🐈", received())
    }

    /** As on every page that is typed in, though a web view keeps its keyboard when only the focus goes. */
    @Test fun aDragDownPutsTheKeyboardAway() {
        val renderer = show()
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        compose.runOnIdle { renderer.focus(showKeyboard = true) }
        compose.waitUntil(10_000) { keyboardIsUp }
        compose.onRoot().performTouchInput { swipeDown(startY = height * 0.1f, endY = height * 0.3f) }
        compose.waitUntil(5_000) { !renderer.view.showsKeyboard() }
    }

    @Test fun imeCommitThenEnterDoesNotSendADuplicateCharacterOrBackspace() {
        val renderer = show()
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        compose.runOnIdle { renderer.focus(showKeyboard = true) }
        script(renderer, "codyncTerminal.focus()")
        val active = editor(renderer)
        script(renderer, "window.fixtureKeys = []; for (const type of ['keydown', 'keyup', 'input', 'compositionend']) document.addEventListener(type, e => window.fixtureKeys.push([type,e.key,e.keyCode,e.inputType,e.data,e.target.value]), true)")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        var expectedBytes = 0
        for (text in listOf("café 🐈", "next")) {
            val committed = CompletableDeferred<Boolean>()
            compose.runOnUiThread {
                val handler = active.handler ?: android.os.Handler(android.os.Looper.getMainLooper())
                handler.post { committed.complete(active.commitText(text, 1)) }
            }
            val delivered = runBlocking { withTimeout(5_000) { committed.await() } }
            assertTrue(delivered)
            script(renderer, "true")
            instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_ENTER)
            instrumentation.waitForIdleSync()
            expectedBytes += text.toByteArray().size + 1 // The text, then Enter's carriage return.
            pollUntil(5_000) { receivedBytes() >= expectedBytes }
        }
        // sleep-ok: a negative check, that no duplicate character or backspace follows the last Enter.
        android.os.SystemClock.sleep(1_000)
        assertEquals("Fixture input events: " + script(renderer, "window.fixtureKeys"), "café 🐈\rnext\r", received())
    }

    @Test fun anImeCompositionSendsOnlyItsFinalUnicodeText() {
        val renderer = show()
        compose.waitUntil(5_000) { renderer.view.hasWindowFocus() }
        compose.runOnIdle { renderer.focus(showKeyboard = true) }
        script(renderer, "codyncTerminal.focus()")
        val active = editor(renderer)
        val composed = CompletableDeferred<Boolean>()
        script(renderer, "window.fixtureKeys = []; for (const type of ['keydown', 'keyup', 'input', 'compositionstart', 'compositionupdate', 'compositionend']) document.addEventListener(type, e => window.fixtureKeys.push([type,e.key,e.keyCode,e.inputType,e.data,e.target.value]), true)")
        compose.runOnUiThread {
            val handler = active.handler ?: android.os.Handler(android.os.Looper.getMainLooper())
            handler.post { composed.complete(active.setComposingText("cafe", 1) &&
                active.setComposingText("café 🐈", 1) && active.finishComposingText()) }
        }
        val delivered = runBlocking { withTimeout(5_000) { composed.await() } }
        assertTrue(delivered)
        compose.waitUntil(5_000) { receivedBytes() >= "café 🐈".toByteArray().size }
        assertEquals("café 🐈", received())
        // The JS bridge reports committed bytes before WebView has necessarily
        // acknowledged its cleared editor to Android's IME. Await that boundary
        // before mixing this synthetic composition with a hardware delete.
        runBlocking { withTimeout(5_000) {
            while (true) {
                val empty = CompletableDeferred<Boolean>()
                compose.runOnUiThread {
                    val handler = active.handler ?: android.os.Handler(android.os.Looper.getMainLooper())
                    handler.post { empty.complete(active.getTextBeforeCursor(256, 0)?.isEmpty() == true &&
                        active.getTextAfterCursor(256, 0)?.isEmpty() == true) }
                }
                val acknowledged = empty.await()
                if (acknowledged) break
                kotlinx.coroutines.delay(50)
            }
        } }
        // Straight to the terminal: the keyboard service learns that this composition is over only later, and until then it
        // answers a Delete by erasing from its own copy of the text, so no key reaches the page.
        compose.runOnUiThread { for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) renderer.view.dispatchKeyEvent(KeyEvent(action, KeyEvent.KEYCODE_DEL)) }
        pollUntil(5_000) { receivedBytes() >= "café 🐈".toByteArray().size + 1 } // The text, then the delete (0x7f).
        assertEquals("Fixture input events: " + script(renderer, "window.fixtureKeys"), "café 🐈\u007f", received())
    }

    @Test fun leavingTheSurfaceCancelsAnUnacknowledgedWrite() {
        val visible = mutableStateOf(true)
        val renderer = show(visible = visible)
        script(renderer, "codyncTerminal.write = function() {}")
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val write = scope.async { renderer.write("pending".toByteArray()) }
        script(renderer, "true") // Drain the posted write before removing its view.
        compose.runOnIdle { visible.value = false }
        compose.waitUntil { renderer.disposed }
        runBlocking {
            try { write.await(); fail("A removed renderer must cancel its waiting writer") }
            catch (_: CancellationException) { }
        }
        scope.cancel()
    }

    @Test fun onlyHttpLinksOpenAndOutputCannotWriteTheClipboardByItself() {
        val links = CopyOnWriteArrayList<String>(); val copies = CopyOnWriteArrayList<String>()
        compose.setContent { TerminalSurface(Modifier.fillMaxWidth().height(400.dp), ready::set, {}, { _, _ -> },
            { failures.incrementAndGet() }, { links.add(it.toString()) }, copies::add) }
        compose.waitUntil(15_000) { ready.get() != null || failures.get() != 0 }
        val renderer = requireNotNull(ready.get())
        script(renderer, "CodyncTerminal.openLink('javascript:alert(1)'); CodyncTerminal.openLink('file:///private'); CodyncTerminal.openLink('https://user:pass@example.com/'); CodyncTerminal.openLink('https://example.com/setup')")
        compose.waitUntil { links.isNotEmpty() }
        assertEquals(listOf("https://example.com/setup"), links)
        write(renderer, "\u001b]52;c;ZmFrZQ==\u0007".toByteArray())
        assertTrue(copies.isEmpty())
    }

    @Test fun aTerminatedRendererReleasesItsViewWithoutTerminatingTheActivity() {
        org.junit.Assume.assumeTrue(android.os.Build.HARDWARE in listOf("ranchu", "goldfish"))
        var visible by mutableStateOf(true)
        compose.setContent {
            if (visible) TerminalSurface(Modifier.fillMaxWidth().height(400.dp), ready::set, {}, { _, _ -> }, {
                failures.incrementAndGet(); visible = false
            }) else androidx.compose.material3.Text("Terminal failed safely")
        }
        compose.waitUntil(15_000) { ready.get() != null || failures.get() != 0 }
        val renderer = requireNotNull(ready.get())
        compose.runOnIdle { assertTrue(requireNotNull(renderer.view.webViewRenderProcess).terminate()) }
        compose.waitUntil(5_000) { failures.get() == 1 }
        compose.onNodeWithText("Terminal failed safely").assertIsDisplayed()
        assertTrue(renderer.disposed)
    }
}
