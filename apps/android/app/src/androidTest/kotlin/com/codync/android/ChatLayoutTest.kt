package com.codync.android

import android.graphics.Bitmap
import android.os.Build
import androidx.activity.compose.setContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import com.codync.android.design.Palette
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import java.io.File

class ChatLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun aRoundWithAnotherBotIsOneCapsuleThatNeverSaysWhatWasSaid() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        val dex = Bot("link-preview", "Dex"); val miles = Bot("miles-preview", "Miles")
        val both = Bot("conversation-preview", "Dex ⇄ Miles", kind = "group", members = listOf(dex.id, miles.id), conversation = BotConversation())
        val link = Entry("link", 1, dex.id, rev = 1, kind = "notice", createdAt = System.currentTimeMillis(), data = buildJsonObject {
            put("text", "Review the fix.")
            put("conversation", buildJsonObject { put("id", both.id); put("name", miles.name); put("bot", miles.id); put("topic", "The fix"); put("state", "waiting") })
        })
        val state = AppState(previewComputer, loading = false, selectedBot = dex.id, bots = listOf(dex, miles, both),
            connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct),
            historyEnd = mapOf(dex.id to HistoryEnd.Complete), entries = listOf(link))
        compose.runOnUiThread { compose.activity.setContent { Hosted { ChatScreen(state, store, {}) } } }
        // The line reads as one label (its content description), like iOS's combined element.
        compose.onNodeWithContentDescription("Miles The fix Waiting").assertIsDisplayed()
        compose.onNode(hasText("Review the fix.", substring = true) or hasContentDescription("Review the fix.", substring = true)).assertDoesNotExist()
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") == "true") {
            val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
            File(compose.activity.cacheDir, "bot-message-preview.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    @Test fun aLongTitleStaysInTheMiddleBesideTheHeadersButtons() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        val bot = Bot("long-title", "A long name that fills the available space between all header buttons")
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot))
        compose.runOnUiThread { compose.activity.setContent { Hosted { ChatScreen(state, store, {}) } } }
        val title = compose.onNode(chatTitle and hasText(bot.name)).fetchSemanticsNode().boundsInRoot
        val find = compose.onNodeWithContentDescription("Find in conversation").fetchSemanticsNode().boundsInRoot
        assertTrue(title.width > 0 && title.right <= find.left)
        assertEquals(compose.onRoot().fetchSemanticsNode().boundsInRoot.center.x, title.center.x, 1f)
    }

    @Test fun aShortConversationStartsAtTheTopAndRetainsContextActions() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        val bot = Bot("layout-preview", "Scout", avatarColor = "green", avatarShape = "cloud")
        val sent = "Add a weekly totals helper and check its tests."
        val reply = "I added the helper and a test. All four tests pass."
        val now = System.currentTimeMillis()
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot),
            connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct),
            historyEnd = mapOf(bot.id to HistoryEnd.Complete), entries = listOf(
                Entry("user-layout", 1, bot.id, rev = 1, kind = "user", data = buildJsonObject { put("text", sent) }, createdAt = now),
                Entry("agent-layout", 2, bot.id, rev = 1, kind = "agent", data = buildJsonObject { put("text", reply); put("author", bot.id); put("final", true) }, createdAt = now)))
        var fill = Color.Unspecified
        compose.runOnUiThread { compose.activity.setContent { Hosted { fill = Palette.bubbleAgent; ChatScreen(state, store, {}) } } }
        compose.onNodeWithText("You").assertDoesNotExist()
        compose.onNodeWithText("Message actions").assertDoesNotExist()
        compose.onNodeWithText("Reply").assertDoesNotExist()
        compose.onAllNodesWithText(bot.name).assertCountEquals(1)
        val user = compose.onNode(hasText(sent) and hasClickAction())
        val agent = compose.onNode(hasText(reply) and hasClickAction())
        val userBounds = user.fetchSemanticsNode().boundsInRoot
        val agentBounds = agent.fetchSemanticsNode().boundsInRoot
        val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
        assertTrue(userBounds.left > agentBounds.left)
        assertTrue(userBounds.right > agentBounds.right)
        // The reply sits in its bubble: the fill shows between the edge and the words (iOS `aReplySitsInItsBubble`).
        val bubble = agent.captureToImage().toPixelMap()
        assertEquals(fill, bubble[bubble.width / 50, bubble.height / 2])
        // Like the iPhone's list, a conversation shorter than the screen starts at the top.
        assertTrue(userBounds.top < root.height / 2)
        compose.onNodeWithContentDescription("Add files").assertIsDisplayed()
        compose.onNodeWithContentDescription("Call").assertIsDisplayed()
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") == "true") {
            val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
            File(compose.activity.cacheDir, "layout-chat-preview.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        // Held in its middle: the rounded corners are outside the bubble.
        user.performTouchInput { longClick() }
        compose.onNodeWithText("Reply").assertIsDisplayed()
        compose.onNodeWithContentDescription("👍").assertIsDisplayed()
        compose.onNodeWithText("Copy").assertIsDisplayed()
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        compose.onNodeWithText("Copy").assertDoesNotExist()
    }

    @Test fun queuedMessagesWaitOnTheComposerWithSendNowAndRemove() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        // Working in a room: its own chat's messages still wait (and the working indicator's animation stays out of the test).
        val bot = Bot("queue-preview", "Scout", status = "working", workingChat = "room-preview")
        val now = System.currentTimeMillis()
        fun user(id: String, seq: Long, text: String, status: String) =
            Entry(id, seq, bot.id, rev = seq, kind = "user", turn = seq, createdAt = now + seq, data = buildJsonObject { put("text", text); put("status", status) })
        val first = "Also update the changelog."
        val second = "And run the linter before you finish."
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot),
            connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct),
            historyEnd = mapOf(bot.id to HistoryEnd.Complete), hello = buildJsonObject { put("version", VersionMismatch.MIN_HOST) }, entries = listOf(
                user("asked", 1, "Add a weekly totals helper.", "sent"), user("queued-1", 2, first, "queued"), user("queued-2", 3, second, "queued")))
        compose.runOnUiThread { compose.activity.setContent { Hosted { ChatScreen(state, store, {}) } } }
        // Each waits once, on the composer, oldest first; the chat shows only what went out.
        compose.onAllNodesWithText(first).assertCountEquals(1)
        compose.onAllNodesWithText(second).assertCountEquals(1)
        val above = compose.onNodeWithText(first).fetchSemanticsNode().boundsInRoot
        val below = compose.onNodeWithText(second).fetchSemanticsNode().boundsInRoot
        val box = compose.onNodeWithContentDescription("Add files").fetchSemanticsNode().boundsInRoot
        assertTrue(above.bottom <= below.top && below.bottom <= box.top)
        compose.onAllNodesWithContentDescription("Send now").assertCountEquals(2)
        compose.onAllNodesWithContentDescription("Remove").assertCountEquals(2)
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") == "true") {
            val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
            File(compose.activity.cacheDir, "queued-messages-preview.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    @Test fun theTitleOpensTheBotsDetailsOnDetails() {
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val store = previewStore()
        val bot = Bot("details-preview", "Scout")
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot), historyEnd = mapOf(bot.id to HistoryEnd.Complete),
            hello = buildJsonObject { put("version", VersionMismatch.MIN_HOST) })
        compose.runOnUiThread { compose.activity.setContent { Hosted { ChatScreen(state, store, {}) } } }
        compose.onNode(chatTitle).performClick()
        // Details first, with the routines; then Library, Memory and Settings, as on the iPhone.
        compose.onNode(hasText("Details") and isSelected()).assertIsDisplayed()
        compose.onNodeWithText("Library").assertIsDisplayed()
        compose.onNodeWithText("Memory").assertIsDisplayed()
        // The sheet merges plain text into itself, so the heading is found unmerged.
        compose.onNodeWithText("Routines", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Settings").performClick()
        compose.onNodeWithText("Notifications").performScrollTo().assertIsDisplayed()
    }
}
