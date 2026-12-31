package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.codync.android.design.LocalTabShown
import com.codync.android.design.NavStack
import com.codync.android.design.Text
import com.codync.android.design.plainButton
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class NavStackTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    /** A page pushed over one with its key (two conversations between bots opened from each other) shows, without the
     *  two pages taking one keyed slot, which threw. */
    @Test fun aPagePushedOverItsOwnKeyShowsOnce() {
        val stack = mutableStateOf(listOf("list", "chat"))
        compose.setContent { Hosted { NavStack(stack.value, key = { it }, pop = {}) { Text("page $it") } } }
        compose.onNodeWithText("page chat").assertIsDisplayed()
        compose.mainClock.autoAdvance = false
        stack.value = listOf("list", "chat", "chat")
        compose.mainClock.advanceTimeBy(100)
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        compose.onNodeWithText("page chat").assertIsDisplayed()
        compose.onNodeWithText("page list").assertDoesNotExist()
    }

    /** The page under another keeps what it was at, as a list's open search; one that was left starts anew when it is pushed
     *  again, as on iOS (the box of a new thread had the message of the last one in it). */
    @Test fun aPageThatWasLeftStartsAnewAndTheOneUnderItStays() {
        val stack = mutableStateOf(listOf("list"))
        compose.setContent {
            Hosted {
                NavStack(stack.value, key = { it }, pop = {}) { page ->
                    var taps by rememberSaveable { mutableIntStateOf(0) }
                    Text("$page tapped $taps", Modifier.plainButton { taps++ })
                }
            }
        }
        fun show(vararg pages: String) { stack.value = pages.toList(); compose.waitForIdle() }
        compose.onNodeWithText("list tapped 0").performClick()
        show("list", "new")
        compose.onNodeWithText("new tapped 0").performClick()
        // The new thread's chat takes the page's place, then Back.
        show("list", "thread")
        compose.onNodeWithText("thread tapped 0").performClick()
        show("list")
        compose.onNodeWithText("list tapped 1").assertIsDisplayed()
        show("list", "new")
        compose.onNodeWithText("new tapped 0").assertIsDisplayed()
        show("list")
        show("list", "thread")
        compose.onNodeWithText("thread tapped 0").assertIsDisplayed()
    }

    /** Every tab stays composed, so the pages of one that is hidden leave Back to the one that shows. */
    @Test fun backLeavesTheHiddenTabsPagesAlone() {
        var shown = 0
        var hidden = 0
        compose.setContent {
            Hosted {
                NavStack(listOf("list", "page"), key = { it }, pop = { shown++ }) { Text("shown $it") }
                CompositionLocalProvider(LocalTabShown provides false) {
                    NavStack(listOf("list", "page"), key = { it }, pop = { hidden++ }) { Text("hidden $it") }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals("1 shown, 0 hidden", "$shown shown, $hidden hidden")
    }
}
