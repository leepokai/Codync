package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.NavStack
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** What is left in a page's box as pages come and go over it ([NavStack]). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class LeftPageTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    private var stack by mutableStateOf(listOf("threads"))
    private val boxes = mutableMapOf<String, TextFieldState>()

    private fun show(vararg pages: String) = compose.runOnIdle { stack = pages.toList() }
    private fun type(page: String, words: String) = compose.runOnIdle { boxes.getValue(page).setTextAndPlaceCursorAtEnd(words) }
    private fun words(page: String) = compose.runOnIdle { boxes.getValue(page).text.toString() }

    @Test fun `a new thread's page opens empty after the last one was sent from it`() {
        compose.setContent { NavStack(stack, key = { it }, pop = {}) { page -> boxes[page] = rememberTextFieldState() } }
        type("threads", "crash")
        show("threads", "new thread")
        type("new thread", "Fix the crash")
        // The thread takes the page's place.
        show("threads", "thread")
        type("thread", "And add a test")
        show("threads")
        assertEquals("the page under them keeps its search", "crash", words("threads"))
        show("threads", "new thread")
        assertEquals("", words("new thread"))
        show("threads")
        show("threads", "thread")
        assertEquals("", words("thread"))
    }
}
