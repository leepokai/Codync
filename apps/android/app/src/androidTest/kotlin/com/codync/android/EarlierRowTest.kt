package com.codync.android

import androidx.activity.compose.setContent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import kotlinx.serialization.json.*
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/** The row at a chat's top while its computer may have earlier messages (iOS `EarlierRowTests`). */
class EarlierRowTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val bot = Bot("earlier-preview", "Scout")
    private val row = hasContentDescription("Loading earlier messages")

    private var state by mutableStateOf(AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot),
        connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct)))

    /** The chat holding [messages], its computer not having said yet whether there are earlier ones. */
    private fun open(messages: Int) {
        val store = previewStore()
        state = state.copy(entries = (1L..messages).map(::message))
        // The row's spinner never comes to rest.
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { compose.activity.setContent { Hosted { ChatScreen(state, store, {}) } } }
        settle()
    }

    private fun settle() = repeat(60) { compose.mainClock.advanceTimeByFrame() }

    private fun message(n: Long) = Entry("e$n", n, bot.id, rev = n, kind = "agent", turn = n, createdAt = System.currentTimeMillis(),
        data = buildJsonObject { put("text", "Reply $n"); put("author", bot.id); put("final", true) })

    /** The answer that there are none took the row out, and everything under it went up by its height. */
    @Test fun aShortChatStandsStillWhenThereIsNothingEarlier() {
        open(messages = 3)
        fun places() = (1..3).map { compose.onNodeWithText("Reply $it").fetchSemanticsNode().boundsInRoot }
        // Drawn, if in no room: that is what asks the computer.
        compose.onNode(row).assertExists()
        val before = places()
        compose.runOnUiThread { state = state.copy(historyEnd = mapOf(bot.id to HistoryEnd.Complete)) }
        settle()
        compose.onNode(row).assertDoesNotExist()
        assertEquals(before, places())
    }

    @Test fun aReaderWhoScrollsUpSeesThatMessagesLoad() {
        open(messages = 60)
        compose.onNodeWithText("Reply 60").assertIsDisplayed()
        repeat(30) {
            if (compose.onAllNodes(row).fetchSemanticsNodes().isEmpty()) {
                compose.onRoot().performTouchInput { swipeDown(startY = height * 0.3f, endY = height * 0.7f) }
                settle()
            }
        }
        // Its spinner, inside the space around it.
        compose.onNode(row).assertHeightIsEqualTo(14.dp)
    }
}
