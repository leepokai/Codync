package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.OlderThreads
import com.codync.android.design.LocalTabShown
import com.codync.android.design.OnLeave
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** What a page lets go of as its tab hides behind another one, where it stays composed ([TabLayer], [OnLeave]), and what it leaves until it shows. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class HiddenTabTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    @Test fun `a field lets go of the keyboard as its tab hides`() {
        var shown by mutableStateOf(true)
        compose.setContent {
            Column {
                // As the page in front does: a window whose field lets go of the focus gives it to the first that can take it.
                Box(Modifier.size(1.dp).focusable())
                TabLayer(shown) { BasicTextField(rememberTextFieldState("Fix the crash"), Modifier.testTag("box")) }
            }
        }
        compose.onNodeWithTag("box").requestFocus()
        compose.onNodeWithTag("box").assertIsFocused()
        compose.runOnIdle { shown = false }
        // A hidden tab says nothing of itself: read once it shows again.
        compose.runOnIdle { shown = true }
        compose.onNodeWithTag("box").assertIsNotFocused()
    }

    @Test fun `what a page turned on is let go of once, as its tab hides, as another takes its place or as the page goes`() {
        var shown by mutableStateOf(true)
        var open by mutableStateOf(true)
        var on by mutableStateOf("first")
        val left = mutableListOf<String>()
        compose.setContent { CompositionLocalProvider(LocalTabShown provides shown) { if (open) OnLeave(on) { left += it } } }
        fun after(change: () -> Unit): List<String> {
            compose.runOnIdle(change)
            return compose.runOnIdle { left.toList() }
        }
        assertEquals(listOf("first"), after { on = "second" })
        assertEquals(listOf("first", "second"), after { shown = false })
        assertEquals("gone behind another tab, where it was let go of already", listOf("first", "second"), after { open = false })
        assertEquals(listOf("first", "second"), after { shown = true; open = true })
        assertEquals(listOf("first", "second", "second"), after { open = false })
    }

    @Test fun `older threads are asked for only once the thread list's tab shows`() {
        var shown by mutableStateOf(false)
        var mac by mutableStateOf(AppState(Computer("mac", "Mac", "mac"), hello = JsonObject(mapOf("threadKeepDays" to JsonPrimitive(30))),
            actualConnection = LinkState.Ready(HostRoute.Direct)))
        var asked = listOf("nothing drawn yet")
        compose.setContent { TabLayer(shown) { unreadOlderThreads(listOf(mac)).let { SideEffect { asked = it } } } }
        fun after(change: () -> Unit): List<String> {
            compose.runOnIdle(change)
            return compose.runOnIdle { asked }
        }
        assertEquals("the app opened on another tab", emptyList<String>(), after {})
        assertEquals(listOf("mac"), after { shown = true })
        assertEquals("their first page is there", emptyList<String>(), after { mac = mac.copy(olderThreads = OlderThreads(more = false)) })
        assertEquals("the computer came back while another tab shows", emptyList<String>(), after { shown = false; mac = mac.droppingOlderThreads() })
        assertEquals(listOf("mac"), after { shown = true })
    }
}
