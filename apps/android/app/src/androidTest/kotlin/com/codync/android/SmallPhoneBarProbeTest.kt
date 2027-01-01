package com.codync.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.WindowInsetsCompat
import com.codync.android.core.AgentCommand
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/** A probe, never merged: what a status bar of [bar] px does to the two rows, on a page that goes by it and on one that doesn't. */
@RunWith(Parameterized::class)
class SmallPhoneBarProbeTest(private val bar: Int, private val follows: Boolean) {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun aLongListOfCommands() {
        val store = previewStore()
        val bot = Bot("small", "Scout", agentCommands = (1..12).map { AgentCommand("check-$it", "What it checks") })
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = listOf(bot),
            historyEnd = mapOf(bot.id to HistoryEnd.Complete), drafts = mapOf(bot.id to ComposerDraft(bot.id, "/")),
            connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
        val insets = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.statusBars(), Insets.of(0, bar, 0, 0)).build()
        var seen = -1f
        compose.runOnUiThread {
            compose.activity.setContent {
                DeviceConfigurationOverride(DeviceConfigurationOverride.WindowInsets(insets)) {
                    Hosted {
                        val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
                        seen = top.value
                        Box(Modifier.size(360.dp, if (follows) top + GLASS_HEADER_HEIGHT + 226.dp else 328.dp)) { ChatScreen(state, store, {}) }
                    }
                }
            }
        }
        compose.onNodeWithContentDescription("Send").assertIsDisplayed()
        val row = compose.onNodeWithContentDescription("New session").assertIsDisplayed().fetchSemanticsNode()
        val shown = row.boundsInRoot.height
        android.util.Log.i("BarProbe", "bar $bar px (the page sees $seen dp), page ${if (follows) "goes by it" else "328 dp"}: row ${row.size.height}, shown $shown")
        if (!follows) assertEquals("whole at $bar", row.size.height.toFloat(), shown, 1f)
        else if (bar < 100) assertTrue("cut at $bar", row.size.height - shown > 1f)
    }

    companion object {
        @JvmStatic @Parameterized.Parameters(name = "{0} {1}")
        fun rounds() = listOf(0, 24, 63, 74, 75, 76, 100, 136).flatMap { listOf(arrayOf<Any>(it, true), arrayOf<Any>(it, false)) }
    }
}
