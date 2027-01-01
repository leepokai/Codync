package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.design.Space
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** The row under a message box's text: the microphone, its engine menu, and the one button that stops, calls and sends. */
class ComposerRowTest {
    @get:Rule val compose = createComposeRule()
    private var bot by mutableStateOf(Bot("row", "Scout", status = "working"))
    private val state = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
    private var onCall by mutableStateOf<(() -> Unit)?>({})
    private var onInterrupt by mutableStateOf<(() -> Unit)?>(null)
    private var about by mutableStateOf<ArtifactBox?>(null)

    /** A finger on its way to the menu lands on the button beside it if that grows as the reply ends, and starts a call. */
    @Test fun theDictationKeysStayWhicheverButtonEndsTheRow() {
        open()
        val microphone = bounds("Dictate")
        val menu = bounds("Dictation engine")
        bounds("Stop")
        fun stayWhileItBecomes(button: String) {
            // Every frame of the button's change (Motion.morph), not only where it ends.
            repeat(16) {
                compose.mainClock.advanceTimeByFrame()
                assertEquals("the menu, as the button becomes $button", menu, bounds("Dictation engine"))
            }
            assertEquals("the microphone beside $button", microphone, bounds("Dictate"))
            assertTrue("$button lies beside the menu", bounds(button).left >= menu.right)
        }
        bot = bot.copy(status = "idle")
        stayWhileItBecomes("Call")
        val field = compose.onNode(hasSetTextAction())
        field.performTextInput("And the tests")
        stayWhileItBecomes("Send")
        field.performTextClearance()
        stayWhileItBecomes("Call")
        // While a call is on none can start, and the button cuts the bot off as it speaks.
        onCall = null
        stayWhileItBecomes("Send")
        onInterrupt = {}
        stayWhileItBecomes("Interrupt")
        onInterrupt = null
        onCall = {}
        stayWhileItBecomes("Call")
    }

    /** The menu is drawn as the capsule's end, a gap of [Space.s8] before the button: a tap there opens it, as on the iPhone. */
    @Test fun aTapAtTheCapsulesEndOpensTheMenu() {
        bot = bot.copy(status = "idle")
        open()
        val call = bounds("Call")
        compose.onRoot().performTouchInput { click(Offset(call.left - (Space.s8 + 2.dp).toPx(), call.center.y)) }
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithText("On device").assertIsDisplayed()
    }

    /** The box over an artifact never calls: its Send is as near the menu as the chat's Call is. */
    @Test fun aBoxThatNeverCallsKeepsNoRoomForTheCallButton() {
        bot = bot.copy(status = "idle")
        open()
        val beside = bounds("Call").left - bounds("Dictation engine").right
        onCall = null
        about = ArtifactBox("Weekly report", null, { 1f }) {}
        compose.mainClock.advanceTimeBy(1_000)
        assertEquals(beside, bounds("Send").left - bounds("Dictation engine").right)
    }

    private fun open() {
        compose.mainClock.autoAdvance = false
        val store = previewStore()
        compose.setContent {
            Hosted {
                // A chat's messages go on under its box and take each tap it doesn't.
                Box(Modifier.fillMaxSize().clickable {})
                MessageComposer(bot, state, store, onCall, onInterrupt, about = about)
            }
        }
        compose.mainClock.advanceTimeBy(1_000)
    }

    private fun bounds(label: String): Rect = compose.onNodeWithContentDescription(label).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
}
