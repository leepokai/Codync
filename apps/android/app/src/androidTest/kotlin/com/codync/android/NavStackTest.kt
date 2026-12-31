package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import com.codync.android.design.LocalTabShown
import com.codync.android.design.NavStack
import com.codync.android.design.Text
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
