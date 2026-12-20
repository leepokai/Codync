package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class WorkingIndicatorTest {
    @get:Rule val compose = createComposeRule()

    @Test fun stepsUnfoldFromTheActivity() {
        compose.mainClock.autoAdvance = false
        val step = Entry("tool", 0, "bot", 1, "tool", 1, buildJsonObject { put("title", "npm test"); put("status", "in_progress") })
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), listOf(step), details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("npm test").assertDoesNotExist()
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("npm test").assertIsDisplayed()
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("npm test").assertDoesNotExist()
    }

    /** Claude's thinking text arrives as its thinking ends, so the activity unfolds before the turn has steps. */
    @Test fun activityUnfoldsBeforeTheTurnHasSteps() {
        compose.mainClock.autoAdvance = false
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Thinking…"), emptyList(), details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Thinking…").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Nothing yet.").assertIsDisplayed()
    }

    /** Thinking details are off by default: the activity is a plain status line. */
    @Test fun withoutThinkingDetailsTheActivityDoesNotUnfold() {
        compose.mainClock.autoAdvance = false
        val step = Entry("tool", 0, "bot", 1, "tool", 1, buildJsonObject { put("title", "npm test"); put("status", "in_progress") })
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), listOf(step), details = false) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Terminal").assertIsDisplayed().assertHasNoClickAction()
        compose.onNodeWithText("npm test").assertDoesNotExist()
    }

    @Test fun activityUpdatesWithoutMovingHistory() {
        // The live orb runs a frame loop; advance motion explicitly instead of waiting for it to stop.
        compose.mainClock.autoAdvance = false
        val activity = mutableStateOf("Working…")
        lateinit var list: LazyListState
        compose.setContent {
            Hosted {
                list = rememberLazyListState()
                rememberFollowing(list, "first", "message", 1, working = true, bottom = 0.dp)
                LazyColumn(Modifier.size(320.dp).testTag("conversation"), state = list, contentPadding = PaddingValues(0.dp)) {
                    items(30) { Box(Modifier.height(48.dp)) { Text("Message $it") } }
                    item("working") { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = activity.value), emptyList(), details = false) }
                }
            }
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Working…").assertIsDisplayed()
        compose.runOnIdle {
            assertFalse(list.canScrollForward)
            activity.value = "Searching files…"
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Searching files…").assertIsDisplayed()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
        compose.onNodeWithTag("conversation").performTouchInput { swipeDown() }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        var place = 0 to 0
        compose.runOnIdle {
            place = list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset
            activity.value = "Writing a reply…"
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle { assertEquals(place, list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset) }
    }

    /** The keyboard or a taller composer raises the bottom padding: the end stays in view, a reader scrolled up stays put. */
    @Test fun bottomPaddingKeepsTheEndButNotAReaderScrolledUp() {
        compose.mainClock.autoAdvance = false
        val bottom = mutableStateOf(0.dp)
        lateinit var list: LazyListState
        compose.setContent {
            Hosted {
                list = rememberLazyListState()
                rememberFollowing(list, "first", "message", 1, working = false, bottom = bottom.value)
                LazyColumn(Modifier.size(320.dp).testTag("conversation"), state = list, contentPadding = PaddingValues(bottom = bottom.value)) {
                    items(30) { Box(Modifier.height(48.dp)) { Text("Message $it") } }
                }
            }
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle {
            assertFalse(list.canScrollForward)
            bottom.value = 300.dp
        }
        // One frame: the end is asked for in the composition that reads the new padding, with no glide to wait for.
        compose.mainClock.advanceTimeByFrame()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
        compose.onNodeWithTag("conversation").performTouchInput { swipeDown() }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        var place = 0 to 0
        compose.runOnIdle {
            place = list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset
            bottom.value = 0.dp
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle { assertEquals(place, list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset) }
    }

    /** Hundreds of rows loaded above at once (an opened chat's window replacing its preview) leave the newest in view. */
    @Test fun rowsLoadedAboveKeepTheEnd() {
        compose.mainClock.autoAdvance = false
        val oldest = mutableStateOf(280)
        lateinit var list: LazyListState
        compose.setContent {
            Hosted {
                list = rememberLazyListState()
                rememberFollowing(list, "message ${oldest.value}", "message 299", 1, working = false, bottom = 0.dp)
                LazyColumn(Modifier.size(320.dp), state = list) {
                    items((oldest.value until 300).toList(), key = { it }) { Box(Modifier.height(48.dp)) { Text("Message $it") } }
                }
            }
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle {
            assertFalse(list.canScrollForward)
            oldest.value = 0
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
        compose.onNodeWithText("Message 299").assertIsDisplayed()
    }

    /** A new last row, laid out under the message box, is glided to: the rows are seen moving up instead of jumping there. */
    @Test fun aNewLastRowIsGlidedTo() {
        compose.mainClock.autoAdvance = false
        val count = mutableStateOf(30)
        lateinit var list: LazyListState
        compose.setContent {
            Hosted {
                list = rememberLazyListState()
                rememberFollowing(list, "message 0", "message ${count.value - 1}", 1, working = false, bottom = 100.dp, mine = true)
                LazyColumn(Modifier.size(320.dp), state = list, contentPadding = PaddingValues(bottom = 100.dp)) {
                    items((0 until count.value).toList(), key = { it }) { Box(Modifier.height(48.dp)) { Text("Message $it") } }
                }
            }
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle {
            assertFalse(list.canScrollForward)
            count.value = 31
        }
        // Partway through the 0.4 s glide the list is still on its way down.
        compose.mainClock.advanceTimeBy(100)
        compose.runOnIdle { assertTrue(list.canScrollForward) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.runOnIdle { assertFalse(list.canScrollForward) }
    }

    @Test fun longStepsOpenOnTheNewestWithoutComposingEveryRow() {
        compose.mainClock.autoAdvance = false
        val steps = (1..50).map { at ->
            Entry("tool$at", 0, "bot", at.toLong(), "tool", at.toLong(), buildJsonObject { put("title", "Check $at"); put("status", "in_progress") })
        }
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), steps, details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 50").assertIsDisplayed()
        compose.onNodeWithText("Check 1").assertDoesNotExist()
    }

    @Test fun expandedStepsKeepTheirStateAfterScrollingAwayAndBack() {
        compose.mainClock.autoAdvance = false
        val steps = (1..50).map { at ->
            Entry("tool$at", 0, "bot", at.toLong(), "tool", at.toLong(), buildJsonObject {
                put("title", "Check $at"); put("status", "completed"); put("output", "Output $at")
            })
        }
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), steps, details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        repeat(6) {
            compose.onNodeWithTag("working-steps").performTouchInput { swipeDown() }
            compose.mainClock.advanceTimeBy(200)
            compose.waitForIdle()
        }
        compose.onNodeWithText("Check 1").assertIsDisplayed().performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Output 1").assertIsDisplayed()
        repeat(6) {
            compose.onNodeWithTag("working-steps").performTouchInput { swipeUp() }
            compose.mainClock.advanceTimeBy(200)
            compose.waitForIdle()
        }
        compose.onNodeWithText("Output 1").assertDoesNotExist()
        repeat(6) {
            compose.onNodeWithTag("working-steps").performTouchInput { swipeDown() }
            compose.mainClock.advanceTimeBy(200)
            compose.waitForIdle()
        }
        compose.onNodeWithText("Output 1").assertIsDisplayed()
    }

    @Test fun appendedStepsFollowOnlyWhileTheReaderStaysAtTheEnd() {
        compose.mainClock.autoAdvance = false
        fun step(at: Int) = Entry("tool$at", 0, "bot", at.toLong(), "tool", at.toLong(), buildJsonObject {
            put("title", "Check $at"); put("status", "in_progress")
        })
        val steps = mutableStateOf((1..40).map(::step))
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), steps.value, details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 40").assertIsDisplayed()
        compose.runOnIdle { steps.value = steps.value + step(41) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 41").assertIsDisplayed()
        repeat(6) {
            compose.onNodeWithTag("working-steps").performTouchInput { swipeDown() }
            compose.mainClock.advanceTimeBy(200)
            compose.waitForIdle()
        }
        compose.onNodeWithText("Check 1").assertIsDisplayed()
        compose.runOnIdle { steps.value = steps.value + step(42) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 1").assertIsDisplayed()
        compose.onNodeWithText("Check 42").assertDoesNotExist()
    }

    /** TalkBack scrolls with its scroll actions, never a drag: scrolling up still stops the follow, and
     *  scrolling back to the end resumes it. */
    @Test fun appendedStepsDoNotPullASemanticScrollUpToTheEnd() {
        compose.mainClock.autoAdvance = false
        fun step(at: Int) = Entry("tool$at", 0, "bot", at.toLong(), "tool", at.toLong(), buildJsonObject {
            put("title", "Check $at"); put("status", "in_progress")
        })
        val steps = mutableStateOf((1..40).map(::step))
        compose.setContent { Hosted { WorkingIndicator(Bot("bot", "Bot", status = "working", activity = "Terminal"), steps.value, details = true) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText("Terminal").performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 40").assertIsDisplayed()
        // The follow itself is untouched by following: a new step still pulls the end into view.
        compose.runOnIdle { steps.value = steps.value + step(41) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 41").assertIsDisplayed()
        // No drag anywhere below: only the list's own scroll actions, as TalkBack sends them.
        compose.onNodeWithTag("working-steps").performScrollToIndex(0)
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 1").assertIsDisplayed()
        compose.onNodeWithText("Check 41").assertDoesNotExist()
        compose.runOnIdle { steps.value = steps.value + step(42) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 1").assertIsDisplayed()
        compose.onNodeWithText("Check 42").assertDoesNotExist()
        // Back at the end the same way, the next step follows again.
        compose.onNodeWithTag("working-steps").performScrollToIndex(41)
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 42").assertIsDisplayed()
        compose.runOnIdle { steps.value = steps.value + step(43) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithText("Check 43").assertIsDisplayed()
    }
}
