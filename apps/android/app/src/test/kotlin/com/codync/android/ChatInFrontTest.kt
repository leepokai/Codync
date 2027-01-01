package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.Bot
import com.codync.android.core.Computer
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** Which of the Bots tab's chats is read while they change places ([LocalStandsAside]): the one in front, in every frame of it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class ChatInFrontTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    private val mac = AppState(Computer("mac", "mac", "mac"), loading = false, bots = listOf(Bot("atlas"), Bot("scout"), Bot("talk")))
    private var chats by mutableStateOf(listOf(ShownChat("mac", "atlas")))
    /** The drawer covers the tab, or another tab does. */
    private var covered by mutableStateOf(true)
    /** The chats some frame drew as the one in front. */
    private val read = mutableSetOf<String>()

    private fun showBotsTab() = compose.setContent {
        CompositionLocalProvider(LocalStandsAside provides covered) {
            BotsTab(chats, listOf(mac), ChatOnTabs({}), back = {}, none = {}) { page, _ ->
                val inFront = !LocalStandsAside.current
                SideEffect { if (inFront) read += page.selectedBot.orEmpty() }
            }
        }
    }

    @Test fun `the chat left for another one is never read on its way out`() {
        showBotsTab()
        compose.runOnIdle {
            assertEquals(emptySet<String>(), read)
            covered = false
            chats = listOf(ShownChat("mac", "scout"))
        }
        compose.runOnIdle { assertEquals(setOf("scout"), read) }
    }

    @Test fun `a chat under the page opened over it is read once that page is gone`() {
        showBotsTab()
        compose.runOnIdle {
            covered = false
            chats = chats + ShownChat("mac", "talk")
        }
        compose.runOnIdle {
            assertEquals(setOf("talk"), read)
            chats = chats.dropLast(1)
        }
        compose.runOnIdle { assertEquals(setOf("talk", "atlas"), read) }
    }
}
