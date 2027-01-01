package com.codync.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.design.LinkButton
import com.codync.android.design.Text
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class ConversationKeyboardTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Volatile private var keyboardIsUp = false

    @Test fun conversationTapClearsFocusButButtonTapKeepsIt() {
        compose.activity.setContent {
            Hosted {
                Column {
                    val draft = remember { mutableStateOf("Draft") }
                    BasicTextField(draft.value, { draft.value = it }, Modifier.testTag("composer"))
                    ConversationList(rememberLazyListState(), listOf(ArrivingRow("first", false), ArrivingRow("message", false)), 1, false, PaddingValues(0.dp)) {
                        item { Text("Conversation background") }
                        item { LinkButton("Keep editing", action = {}) }
                    }
                }
            }
        }
        compose.onNodeWithTag("composer").performClick().assertIsFocused()
        compose.onNodeWithText("Keep editing").performTouchInput { click() }
        compose.onNodeWithTag("composer").assertIsFocused()
        compose.onNodeWithText("Conversation background").performTouchInput { click() }
        compose.onNodeWithTag("composer").assertIsNotFocused().assertTextEquals("Draft")
    }

    /** Anywhere else a drag down puts the keyboard away; a chat's stays for its message, over the messages that scroll. */
    @Test fun aDragDownInAChatLeavesTheKeyboardToItsMessage() {
        val message = typeAMessage(about = null)
        dragDown()
        message.assertIsFocused()
        assertTrue(keyboardIsUp)
    }

    /** An artifact has its page's height back, and the box over it stays open. */
    @Test fun aDragDownOverAnArtifactPutsTheKeyboardAway() {
        var folded = false
        val message = typeAMessage(ArtifactBox("Weekly report", ArtifactBoxToggle.Draft, { 1f }) { folded = true })
        dragDown()
        message.assertIsNotFocused()
        compose.waitUntil(5_000) { !keyboardIsUp }
        assertFalse(folded)
    }

    /** Past its eight lines the message scrolls in its box, and a drag on it is that. */
    @Test fun aDragOnALongMessageAboutAnArtifactLeavesTheKeyboardUp() {
        val message = typeAMessage(ArtifactBox("Weekly report", ArtifactBoxToggle.Draft, { 1f }) {})
        message.performTextReplacement((1..12).joinToString("\n") { "Point $it" })
        message.performTouchInput { swipeDown() }
        message.assertIsFocused()
        assertTrue(keyboardIsUp)
    }

    /** Which of the two knows first, and what a drag does that comes in between. */
    @Test fun whoKnowsOfTheKeyboardFirst() {
        val lines = mutableListOf<String>()
        fun window() = compose.activity.window.decorView.showsKeyboard()
        for (waits in listOf("window", "page")) repeat(20) { n ->
            val field = mutableStateOf("")
            compose.activity.setContent {
                Hosted {
                    HearsKeyboard { keyboardIsUp = it }
                    Column(Modifier.fillMaxSize().imePadding()) {
                        Box(Modifier.weight(1f)) {
                            ConversationList(rememberLazyListState(), listOf(ArrivingRow("message", false)), 1, false, PaddingValues(0.dp)) {
                                items(60) { Text("Line $it") }
                            }
                        }
                        BasicTextField(field.value, { field.value = it }, Modifier.testTag("field"))
                    }
                }
            }
            compose.waitUntil(10_000) { !window() && !keyboardIsUp }
            val message = compose.onNodeWithTag("field")
            message.performClick().assertIsFocused()
            val from = android.os.SystemClock.uptimeMillis()
            compose.waitUntil(10_000) { if (waits == "window") window() else keyboardIsUp }
            val page = keyboardIsUp
            val at = android.os.SystemClock.uptimeMillis() - from
            dragDown()
            val after = keyboardIsUp
            val kept = message.fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Focused]
            lines += "waits for the $waits, $n: window up after $at ms, page knew: $page, knew after the drag: $after, drag missed: $kept"
        }
        org.junit.Assert.fail(lines.joinToString("\n", "\n"))
    }

    @Volatile private var knew: Boolean? = null

    /** The same drag twice: as the window hears of the keyboard, then once the page did. */
    @Test fun aDragBeforeThePageKnowsIsMissed() {
        val lines = mutableListOf<String>()
        val ime = androidx.core.view.WindowInsetsCompat.Type.ime()
        val decor = compose.activity.window.decorView
        repeat(6) { n ->
            val field = mutableStateOf("")
            compose.activity.setContent {
                Hosted {
                    HearsKeyboard { keyboardIsUp = it }
                    Column(Modifier.fillMaxSize().imePadding()) {
                        Box(Modifier.weight(1f)) {
                            ConversationList(rememberLazyListState(), listOf(ArrivingRow("message", false)), 1, false, PaddingValues(0.dp)) {
                                items(60) { Text("Line $it") }
                            }
                        }
                        BasicTextField(field.value, { field.value = it }, Modifier.testTag("field"))
                    }
                }
            }
            compose.waitUntil(10_000) { !decor.showsKeyboard() && !keyboardIsUp }
            knew = null
            compose.runOnUiThread {
                androidx.core.view.ViewCompat.setOnApplyWindowInsetsListener(decor) { view, insets ->
                    val passed = androidx.core.view.ViewCompat.onApplyWindowInsets(view, insets)
                    if (insets.isVisible(ime) && knew == null) {
                        knew = keyboardIsUp
                        drag(decor)
                    }
                    passed
                }
            }
            val message = compose.onNodeWithTag("field")
            fun focused() = message.fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Focused]
            message.performClick()
            compose.waitUntil(10_000) { knew != null && keyboardIsUp }
            val early = focused()
            compose.runOnUiThread {
                androidx.core.view.ViewCompat.setOnApplyWindowInsetsListener(decor, null)
                drag(decor)
            }
            lines += "$n: page knew as the window heard: $knew, focused after that drag: $early, focused after the same drag once the page knew: ${focused()}"
        }
        org.junit.Assert.fail(lines.joinToString("\n", "\n"))
    }

    private fun drag(view: android.view.View) {
        val start = android.os.SystemClock.uptimeMillis()
        fun finger(action: Int, after: Int, y: Float) {
            val event = android.view.MotionEvent.obtain(start, start + after, action, view.width / 2f, view.height * y, 0)
            view.dispatchTouchEvent(event)
            event.recycle()
        }
        finger(android.view.MotionEvent.ACTION_DOWN, 0, 0.15f)
        for (step in 1..10) finger(android.view.MotionEvent.ACTION_MOVE, step * 16, 0.15f + step * 0.02f)
        finger(android.view.MotionEvent.ACTION_UP, 176, 0.35f)
    }

    /** A message box under a page that scrolls, with the keyboard up for it. */
    private fun typeAMessage(about: ArtifactBox?): SemanticsNodeInteraction {
        val ready = LinkState.Ready(HostRoute.Direct)
        val state = AppState(previewComputer, loading = false, connection = ready, actualConnection = ready)
        val store = previewStore()
        compose.activity.setContent {
            Hosted {
                HearsKeyboard { keyboardIsUp = it }
                Column(Modifier.fillMaxSize().imePadding()) {
                    Box(Modifier.weight(1f)) {
                        ConversationList(rememberLazyListState(), listOf(ArrivingRow("message", false)), 1, false, PaddingValues(0.dp)) {
                            items(60) { Text("Line $it") }
                        }
                    }
                    MessageComposer(Bot("scout", "Scout"), state, store, onCall = null, about = about)
                }
            }
        }
        val message = compose.onNode(hasSetTextAction())
        message.performClick().assertIsFocused()
        compose.waitUntil(5_000) { keyboardIsUp }
        return message
    }

    private fun dragDown() = compose.onRoot().performTouchInput { swipeDown(startY = height * 0.15f, endY = height * 0.35f) }
}
