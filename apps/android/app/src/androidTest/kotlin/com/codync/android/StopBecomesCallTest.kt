package com.codync.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/** A bot's message box on the screen while its reply ends: the button under the finger turns from Stop into Call. */
class StopBecomesCallTest {
    @get:Rule val compose = createComposeRule()
    private var bot by mutableStateOf(Bot("row", "Scout", status = "working"))
    private var called = 0

    @Test fun aFingerThatWentDownOnStopStartsNoCallWhenItLifts() {
        open()
        compose.onNodeWithContentDescription("Stop").performTouchInput { down(center) }
        replyEnds()
        compose.mainClock.advanceTimeBy(CallGuard.QUIET_MS * 4)
        compose.onNodeWithContentDescription("Call").performTouchInput { up() }
        settle()
        assertEquals(0, called)
        afterTheQuietTimeATapCalls()
    }

    @Test fun aTapRightAfterTheReplyEndedStartsNoCall() {
        open()
        replyEnds()
        compose.onNodeWithContentDescription("Call").performTouchInput { click() }
        settle()
        assertEquals(0, called)
        afterTheQuietTimeATapCalls()
    }

    /** TalkBack's double tap acts on the button without a touch on it. */
    @Test fun talkBackCallsOnceTheQuietTimeIsOver() {
        open()
        replyEnds()
        val call = compose.onNodeWithContentDescription("Call").assertIsEnabled()
        call.performSemanticsAction(SemanticsActions.OnClick)
        assertEquals(0, called)
        compose.mainClock.advanceTimeBy(CallGuard.QUIET_MS)
        call.performSemanticsAction(SemanticsActions.OnClick)
        assertEquals(1, called)
    }

    @Test fun aBoxThatOpensWithCallCallsAtOnce() {
        bot = bot.copy(status = "idle")
        open()
        compose.onNodeWithContentDescription("Call").performTouchInput { click() }
        settle()
        assertEquals(1, called)
    }

    private fun afterTheQuietTimeATapCalls() {
        compose.mainClock.advanceTimeBy(CallGuard.QUIET_MS)
        compose.onNodeWithContentDescription("Call").performTouchInput { click() }
        settle()
        assertEquals(1, called)
    }

    private fun replyEnds() {
        bot = bot.copy(status = "idle")
        settle()
    }

    private fun settle() = repeat(3) { compose.mainClock.advanceTimeByFrame() }

    private fun open() {
        compose.mainClock.autoAdvance = false
        val store = previewStore()
        val state = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
        val calls = CallGuard({ compose.mainClock.currentTime }, capture = {})
        compose.setContent { Hosted { MessageComposer(bot, state, store, onCall = { called++ }, calls = calls) } }
        settle()
    }
}
