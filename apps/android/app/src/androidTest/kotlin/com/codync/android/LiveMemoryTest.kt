package com.codync.android

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test

/** The caller seeds and deletes a disposable bot on the isolated fake-agent host. */
class LiveMemoryTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun theMemoryTabShowsTheFileBothLayersAndDreams() {
        val botId = InstrumentationRegistry.getArguments().getString("memoryBot").orEmpty()
        assumeTrue(botId.isNotEmpty())
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val local = LocalStore(context)
        val computer = local.computers().first().copy(urls = listOf("http://10.0.2.2:29322"), route = ConnectionRoute.DirectOnly)
        val channel = runBlocking { HostConnector.connect(computer, local.identity()) }
        try {
            val file = WireJson.decodeFromJsonElement<MemoryFileDetail>(runBlocking {
                channel.call("memoryFile", buildJsonObject { put("botId", botId); put("file", "MEMORY.md"); put("shared", false) })
            })
            val store = compose.computerStore()
            compose.waitUntil(30_000) { store.state.value.bots.any { it.id == botId } }
            val name = store.state.value.bots.single { it.id == botId }.name
            compose.runOnUiThread { store.openBot(botId) }
            // The chat's title opens its details; Memory is one of their pages.
            compose.onNodeWithContentDescription("$name, view details").performClick()
            compose.onNodeWithText("Memory").performClick()
            compose.waitUntil(30_000) { compose.onAllNodesWithText("MEMORY.md").fetchSemanticsNodes().isNotEmpty() }
            // The whole file shows, not a list of facts.
            file.content?.lines()?.firstOrNull { it.isNotBlank() }?.let { compose.onNodeWithText(it, substring = true).assertExists() }
            compose.onNodeWithText("About you").performClick()
            compose.waitUntil(30_000) { compose.onAllNodesWithText("Use what your bots share").fetchSemanticsNodes().isNotEmpty() }
            compose.onNodeWithText("Dreams").performClick()
            compose.waitUntil(30_000) { compose.onAllNodesWithText("Between chats the bot tidies its memory from your own words.").fetchSemanticsNodes().isNotEmpty() }
        } finally { channel.close() }
    }
}
