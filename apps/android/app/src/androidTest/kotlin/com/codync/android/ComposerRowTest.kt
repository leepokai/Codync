package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.design.Space
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** A message box's words and its row: the microphone, its engine menu, and the one button that stops, calls and sends. */
class ComposerRowTest {
    @get:Rule val compose = createComposeRule()
    private var bot by mutableStateOf(Bot("row", "Scout", status = "working"))
    private val state = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
    private var onCall by mutableStateOf<(() -> Unit)?>({})
    private var onInterrupt by mutableStateOf<(() -> Unit)?>(null)
    private var about by mutableStateOf<ArtifactBox?>(null)
    private lateinit var focus: FocusManager

    @Test fun theWordsShareTheButtonsRowUntilTheBoxIsWrittenIn() {
        bot = bot.copy(status = "idle")
        open()
        val call = bounds("Call")
        assertTrue("between the + and the microphone", words().left >= bounds("Add files").right && words().right <= bounds("Dictate").left)
        assertEquals("in their row", call.center.y, words().center.y, 1f)
        compose.onNodeWithContentDescription("Dictation engine").assertIsNotDisplayed()

        write()
        assertTrue("tapped, over the row", words().bottom <= bounds("Dictate").top)
        assertEquals("which hasn't moved", call, bounds("Call"))
        bounds("Dictation engine")

        leave()
        assertEquals("left with nothing in it", call.center.y, words().center.y, 1f)
        write()
        field().performTextInput("And the tests\nof the other two\nand the third")
        compose.mainClock.advanceTimeBy(1_000)
        val whole = words().height
        leave()
        assertEquals("its words wait on one line", bounds("Dictate").center.y, words().center.y, 1f)
        write()
        assertEquals("whole again", whole, words().height, 1f)
    }

    /** The panel takes the keyboard, and a box that folded behind it would jump twice. */
    @Test fun theModelPanelLeavesTheBoxItOpenedFromAsItIs() {
        bot = bot.copy(status = "idle")
        open()
        write()
        val written = words()
        compose.onNodeWithContentDescription("Model").performClick()
        compose.mainClock.advanceTimeBy(2_000)
        field().assertIsNotFocused()
        assertEquals(written, words())
    }

    /** At rest its button doesn't show. */
    @Test fun talkBackHearsTheModelAtRestAndOpensItsPanel() {
        bot = bot.copy(status = "idle")
        open()
        val model = field().fetchSemanticsNode().config[SemanticsActions.CustomActions].single()
        assertTrue(model.label, model.label.startsWith("Model: "))
        compose.runOnIdle { model.action() }
        compose.mainClock.advanceTimeBy(2_000)
        compose.onNodeWithText("Changing the model starts a new agent session. Chat history is kept.").assertExists()
    }

    @Test fun aFallbackKeepsItsMarkOnTheRowAtRest() {
        bot = bot.copy(status = "idle")
        open()
        compose.onNodeWithTag("fallback-mark").assertDoesNotExist()
        bot = bot.copy(agentStep = AgentStep(step = 1, agent = "codex"))
        compose.mainClock.advanceTimeBy(1_000)
        val mark = compose.onNodeWithTag("fallback-mark").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        assertTrue("between the words and the microphone", words().right <= mark.left && mark.right <= bounds("Dictate").left)
        write()
        compose.onNodeWithTag("fallback-mark").assertDoesNotExist()
    }

    /** The model is in its second row, as in a chat's box. */
    @Test fun aNewThreadsBoxOpensAsAChatsDoes() {
        compose.mainClock.autoAdvance = false
        val store = previewStore()
        compose.setContent {
            Hosted {
                focus = LocalFocusManager.current
                ThreadComposer(state, store, "new", takesFiles = false, accessory = { written ->
                    Box(Modifier.waits(written)) { ModelChipLabel("claude-acp", "Sonnet") {} }
                }) { _, _ -> }
            }
        }
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithContentDescription("Model").assertIsNotDisplayed()
        write()
        assertTrue("over the model", words().bottom <= bounds("Model").top)
        assertTrue("beside Send", bounds("Model").right <= bounds("Send").left)
        field().performTextInput("And the tests")
        leave()
        assertEquals("its words wait on one line", bounds("Send").center.y, words().center.y, 1f)
    }

    /** A finger on its way to the menu lands on the button beside it if that grows as the reply ends, and starts a call. */
    @Test fun theDictationKeysStayWhicheverButtonEndsTheRow() {
        open()
        write()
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
        field().performTextInput("And the tests")
        stayWhileItBecomes("Send")
        field().performTextClearance()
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
        write()
        val call = bounds("Call")
        compose.onRoot().performTouchInput { click(Offset(call.left - (Space.s8 + 2.dp).toPx(), call.center.y)) }
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithText("On device").assertIsDisplayed()
    }

    /** The box over an artifact never calls: its Send is as near the menu as the chat's Call is. */
    @Test fun aBoxThatNeverCallsKeepsNoRoomForTheCallButton() {
        bot = bot.copy(status = "idle")
        open()
        write()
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
                focus = LocalFocusManager.current
                // A chat's messages go on under its box and take each tap it doesn't.
                Box(Modifier.fillMaxSize().clickable {})
                // At the screen's end, as in a chat: it grows upward.
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
                    MessageComposer(bot, state, store, onCall, onInterrupt, about = about)
                }
            }
        }
        compose.mainClock.advanceTimeBy(1_000)
    }

    /** A tap in the box: it has the keyboard, and settles. */
    private fun write() {
        field().performClick()
        compose.mainClock.advanceTimeBy(1_000)
    }

    /** The keyboard goes, as when the conversation is tapped. */
    private fun leave() {
        compose.runOnIdle { focus.clearFocus() }
        compose.mainClock.advanceTimeBy(1_000)
    }

    private fun field() = compose.onNode(hasSetTextAction())

    private fun words(): Rect = field().fetchSemanticsNode().boundsInRoot

    private fun bounds(label: String): Rect = compose.onNodeWithContentDescription(label).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
}
