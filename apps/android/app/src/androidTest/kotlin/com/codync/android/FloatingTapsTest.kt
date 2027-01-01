package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import com.codync.android.core.AccessTicket
import com.codync.android.core.Bot
import com.codync.android.core.CallSearchResult
import com.codync.android.core.Entry
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.VersionMismatch
import com.codync.android.design.Space
import com.codync.android.design.TabRowGround
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/**
 * What floats over a chat, an artifact or the bots keeps a tap beside its buttons, as a dialog's card does
 * (`DialogTapsTest`): it isn't one on the link or the row that lies behind it.
 */
class FloatingTapsTest {
    @get:Rule val compose = createComposeRule()
    private val bot = Bot("floating", "Scout", status = "idle")
    private val state = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))

    @Test fun theMessageBoxKeepsATapBetweenItsButtons() = tapStays(::besideAddFiles) { store ->
        MessageComposer(bot, state, store, onCall = {})
    }

    @Test fun theBoxOverAnArtifactKeepsATapBetweenItsButtons() = tapStays(::besideAddFiles) { store ->
        MessageComposer(bot, state, store, onCall = null, about = ArtifactBox("Weekly report", null, { 1f }) {})
    }

    @Test fun theCameraKeepsATapOnItsPicture() {
        CameraStandIn.launch("photo")
        tapStays({ compose.onRoot().performTouchInput { click(center) } }) { CameraCard({ null }, {}) }
    }

    @Test fun theQueueKeepsATapOnItsCount() = tapStays(on("Queued · 12 ↓")) { store ->
        // Long enough to scroll, so it says how many wait.
        QueuedMessages(List(12) { Entry("queued-$it", it.toLong(), bot.id, 1, "user", data = buildJsonObject { put("text", "Message $it") }) }, state, store)
    }

    @Test fun theUpdateCardKeepsATapOnItsWords() = tapStays(on("Update this app")) {
        UpdateNeededCard(state, VersionMismatch.UpdateApp("99.0.0"), {})
    }

    @Test fun aCallsSearchKeepsATapOnItsTitle() = tapStays(on("Google Search")) {
        CallSearchView(CallSearchResult("<p>Weather</p>", ""))
    }

    @Test fun aPendingApprovalKeepsATapOnItsWords() = tapStays(on("Approve on Studio")) {
        AccessBanner(AccessTicket("request", Long.MAX_VALUE, "123456", "computer", "key"), "Studio") {}
    }

    @Test fun theGroundUnderTheTabsKeepsATapBesideThem() = tapStays({ compose.onRoot().performTouchInput { click(center) } }) { TabRowGround(Space.s24) }

    /** Shows [floating] over something that takes taps: a [tap] on it doesn't get there, and one above it does. */
    private fun tapStays(tap: () -> Unit, floating: @Composable (AppStore) -> Unit) {
        var behind = 0
        compose.setContent {
            Hosted {
                Box(Modifier.fillMaxSize().clickable { behind++ })
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { floating(remember { previewStore() }) }
            }
        }
        tap()
        compose.runOnIdle { assertEquals(0, behind) }
        compose.onRoot().performTouchInput { click(topCenter) }
        compose.runOnIdle { assertEquals("above it", 1, behind) }
    }

    private fun on(words: String): () -> Unit = { compose.onNodeWithText(words).performClick() }

    private fun besideAddFiles() {
        val plus = compose.onNodeWithContentDescription("Add files").fetchSemanticsNode().boundsInRoot
        compose.onRoot().performTouchInput { click(Offset(plus.right + Space.s12.toPx(), plus.center.y)) }
    }
}
