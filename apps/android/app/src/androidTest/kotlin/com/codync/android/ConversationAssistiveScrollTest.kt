package com.codync.android

import android.accessibilityservice.AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.design.Text
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/**
 * A chat TalkBack or Switch Access scrolls: with the list's own scroll action, no finger on it (iOS
 * `ConversationAssistiveScrollTests`).
 */
class ConversationAssistiveScrollTest {
    @get:Rule val compose = createComposeRule()

    private val count = mutableIntStateOf(30)
    private val newest = mutableStateOf(48.dp)
    /** The message the reader sends. */
    private val sent = mutableIntStateOf(-1)
    /** The row of tabs gives way to it. */
    private val reading = ReadingBack()
    private lateinit var list: LazyListState

    /** A chat at its newest message. */
    private fun open() {
        compose.mainClock.autoAdvance = false
        compose.setContent {
            Hosted {
                list = rememberLazyListState()
                val last = count.intValue - 1
                val rows = (0..last).map { ArrivingRow("message $it", mine = it == sent.intValue) }
                Box(Modifier.size(320.dp)) {
                    ConversationList(list, rows, rev = 1, working = false, padding = PaddingValues(0.dp), reading = reading) {
                        items((0..last).toList(), key = { it }) { Box(Modifier.height(if (it == last) newest.value else 48.dp)) { Text("Message $it") } }
                    }
                }
            }
        }
        rest()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
    }

    private fun rest() {
        compose.mainClock.advanceTimeBy(2000)
        compose.waitForIdle()
    }

    private fun scroll(rows: Int) {
        val by = with(compose.density) { (48.dp * rows).toPx() }
        compose.onNode(hasScrollAction()).performSemanticsAction(SemanticsActions.ScrollBy) { scroll -> assertTrue(scroll(0f, by)) }
        rest()
    }

    /** A finger reads 100 dp back. */
    private fun drag() {
        compose.onNode(hasScrollAction()).performTouchInput {
            down(center)
            repeat(10) { moveBy(Offset(0f, 10.dp.toPx())) }
            advanceEventTime(300)
            up()
        }
        rest()
    }

    /** TalkBack's way to hear the screen, on or off. */
    private fun exploresByTouch(on: Boolean) {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val manager = instrumentation.targetContext.getSystemService(AccessibilityManager::class.java)
        instrumentation.uiAutomation.run {
            serviceInfo = serviceInfo.apply {
                flags = if (on) flags or FLAG_REQUEST_TOUCH_EXPLORATION_MODE else flags and FLAG_REQUEST_TOUCH_EXPLORATION_MODE.inv()
            }
        }
        compose.waitUntil(10_000) { manager.isTouchExplorationEnabled == on }
        rest()
    }

    private fun place() = compose.runOnIdle { list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset }

    /** What the message box or the newest reply does next used to bring the list back down, past what was being read. */
    @Test fun scrollingUpStaysThereAsMessagesArrive() {
        open()
        scroll(rows = -10)
        val place = place()
        compose.runOnIdle { assertTrue(list.canScrollForward) }
        compose.runOnIdle { count.intValue += 1 }
        rest()
        assertEquals("a new message", place, place())
        compose.runOnIdle { newest.value = 400.dp }
        rest()
        assertEquals("a growing reply", place, place())
        compose.onNodeWithContentDescription("Jump to latest").assertIsDisplayed()
    }

    /** They give way to a chat read back, but for nobody who only hears where they are. */
    @Test fun theTabsStayWhereTheyWereHeard() {
        open()
        scroll(rows = -10)
        compose.runOnIdle { assertFalse("TalkBack's own scroll", reading.isOn) }
        exploresByTouch(true)
        try {
            drag()
            compose.runOnIdle { assertFalse("two fingers, which the chat gets as one", reading.isOn) }
        } finally {
            exploresByTouch(false)
        }
        drag()
        compose.runOnIdle { assertTrue("without TalkBack", reading.isOn) }
    }

    @Test fun scrollingBackDownFollowsAgain() {
        open()
        scroll(rows = -10)
        scroll(rows = 12)
        compose.runOnIdle { count.intValue += 1 }
        rest()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
        compose.onNodeWithContentDescription("Jump to latest").assertDoesNotExist()
    }

    /** As before: Jump to latest and what the reader sends bring the list down from there. */
    @Test fun jumpToLatestAndASentMessageGoBackDown() {
        open()
        scroll(rows = -10)
        compose.onNodeWithContentDescription("Jump to latest").performClick()
        rest()
        compose.runOnIdle { assertFalse("Jump to latest", list.canScrollForward) }
        scroll(rows = -10)
        compose.runOnIdle { sent.intValue = 30; count.intValue = 31 }
        rest()
        compose.runOnIdle { assertFalse("a sent message", list.canScrollForward) }
    }
}
