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
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.design.LinkButton
import com.codync.android.design.Text
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class ConversationKeyboardTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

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
        val ready = LinkState.Ready(HostRoute.Direct)
        val state = AppState(previewComputer, loading = false, connection = ready, actualConnection = ready)
        val store = previewStore()
        compose.activity.setContent {
            Hosted {
                Column(Modifier.fillMaxSize().imePadding()) {
                    Box(Modifier.weight(1f)) {
                        ConversationList(rememberLazyListState(), listOf(ArrivingRow("message", false)), 1, false, PaddingValues(0.dp)) {
                            items(60) { Text("Line $it") }
                        }
                    }
                    MessageComposer(Bot("scout", "Scout"), state, store, onCall = null)
                }
            }
        }
        val message = compose.onNode(hasSetTextAction())
        message.performClick().assertIsFocused()
        compose.waitUntil(5_000) { keyboardIsUp() }
        compose.onRoot().performTouchInput { swipeDown(startY = height * 0.15f, endY = height * 0.35f) }
        message.assertIsFocused()
        assertTrue(keyboardIsUp())
    }

    private fun keyboardIsUp() =
        ViewCompat.getRootWindowInsets(compose.activity.window.decorView)?.isVisible(WindowInsetsCompat.Type.ime()) == true
}
