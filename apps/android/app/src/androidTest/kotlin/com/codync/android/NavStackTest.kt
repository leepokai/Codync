package com.codync.android

import androidx.compose.material3.Text
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import com.codync.android.design.NavStack
import org.junit.Rule
import org.junit.Test

class NavStackTest {
    @get:Rule val compose = createComposeRule()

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
}
