package com.codync.android

import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.junit4.v2.createComposeRule
import com.codync.android.core.*
import kotlinx.serialization.json.*
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class PageStateTest {
    @get:Rule val compose = createComposeRule()

    private fun entry(bot: String, rev: Long, text: String) = Entry("e-$bot", 1, bot, rev, "agent",
        data = buildJsonObject { put("text", text); put("final", false) })

    /** Every event gives a new state; the open chat's page is handed another one only for what it shows. */
    @Test fun anotherBotsUpdatesDoNotDrawTheOpenChatAgain() {
        val bots = listOf(Bot("open", "Open"), Bot("other", "Other"))
        val state = mutableStateOf(AppState(previewComputer, bots = bots, entries = listOf(entry("open", 1, "one"), entry("other", 2, "a"))))
        var drawn = 0
        val shown = mutableListOf<String>()
        compose.setContent {
            val page = rememberUnchanged(state.value.chatPage("open"))
            Page(page) { drawn++; shown += it.entries.single().text }
        }
        compose.waitForIdle()
        repeat(5) { n ->
            compose.runOnIdle {
                state.value = state.value.copy(bots = bots.map { it.copy() }, mirrorRevision = 10L + n,
                    entries = listOf(entry("open", 1, "one"), entry("other", 10L + n, "a".repeat(n + 2))))
            }
        }
        compose.waitForIdle()
        assertEquals(1, drawn)
        compose.runOnIdle { state.value = state.value.copy(entries = listOf(entry("open", 20, "one two"), entry("other", 14, "a"))) }
        compose.waitForIdle()
        assertEquals(listOf("one", "one two"), shown)
    }

    @androidx.compose.runtime.Composable private fun Page(state: AppState, draw: (AppState) -> Unit) = draw(state)
}
