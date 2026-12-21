package com.codync.android

import android.os.Build
import android.view.KeyEvent
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import java.util.UUID

/** A disposable bot on the isolated fake-agent host; no actual agent work is started. */
class LiveSettingsTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    @Test fun botSettingsSaveAProjectAndTurnDefaultNotificationsOff() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("liveHost") == "true")
        assumeTrue(Build.PRODUCT.startsWith("sdk"))
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        assertNull(PushPreferences.activeUser(context))
        val local = LocalStore(context)
        val computer = local.computers().single()
        requireFixtureHost(computer.id)
        val route = computer.copy(urls = listOf("http://10.0.2.2:29322"), route = ConnectionRoute.DirectOnly)
        val channel = runBlocking { HostConnector.connect(route, local.identity()) }
        var clone: String? = null
        try {
            val bots = runBlocking { HostClient.bots(channel) }
            val parent = bots.single { it.name == "Android chat acceptance" }
            val response = runBlocking { channel.call("createBot", BotDraft.from(parent).copy(id = null,
                name = "Settings acceptance " + UUID.randomUUID().toString().take(6), projects = emptyList(), notify = null).body(null)) }
            val bot = HostClient.decode(response.jsonObject.getValue("bot").jsonObject)
            clone = bot.id
            val listingResponse = runBlocking { channel.call("listDirs", body("path" to "/tmp")) }
            val listing = WireJson.decodeFromJsonElement<DirListing>(listingResponse)
            val store = compose.computerStore()
            compose.waitUntil(30_000) { !store.state.value.loading && store.state.value.bots.any { it.id == bot.id } && store.state.value.actualConnection is LinkState.Ready }
            compose.runOnUiThread { store.openBot(null) }
            compose.rosterAction(bot.name, "Edit profile")
            compose.onNode(hasSetTextAction() and hasText(bot.name)).performTextReplacement("Unsaved draft")
            compose.onNodeWithContentDescription("Add project").performScrollTo().performClick()
            val useFolder = "Use “${listing.path.trimEnd('/').substringAfterLast('/').ifEmpty { "/" }}”"
            compose.waitUntil(15_000) { compose.onAllNodesWithText(useFolder).fetchSemanticsNodes().size == 1 }
            InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
            compose.waitUntil(5_000) { compose.onAllNodesWithText(useFolder).fetchSemanticsNodes().isEmpty() }
            compose.onNode(hasSetTextAction() and hasText("Unsaved draft")).performScrollTo().assertIsDisplayed()
            compose.onNodeWithContentDescription("Close").performClick()
            compose.waitUntil(5_000) { compose.onAllNodesWithText("Settings").fetchSemanticsNodes().isEmpty() }
            val cancelledBots = runBlocking { HostClient.bots(channel) }
            val cancelled = cancelledBots.single { it.id == bot.id }
            assertEquals(bot.name, cancelled.name)
            assertEquals(bot.projects, cancelled.projects)
            assertNull(cancelled.notify)
            compose.rosterAction(bot.name, "Edit profile")
            compose.onNodeWithContentDescription("Add project").performScrollTo().performClick()
            compose.waitUntil(15_000) { compose.onAllNodesWithText(useFolder).fetchSemanticsNodes().size == 1 }
            compose.onNodeWithText(useFolder).performClick()
            compose.waitUntil(5_000) { compose.onAllNodesWithText(useFolder).fetchSemanticsNodes().isEmpty() }
            compose.onNodeWithText(listing.path).performScrollTo().assertIsDisplayed()
            compose.onNode(hasText("Notifications") and isToggleable()).performScrollTo().assertIsOn().performClick().assertIsOff()
            compose.onNodeWithContentDescription("Save").performClick()
            compose.waitUntil(15_000) { store.state.value.bots.firstOrNull { it.id == bot.id }?.let { it.notify == false && it.projects == listOf(listing.path) } == true && "editor" !in store.state.value.busy }
            val finalBots = runBlocking { HostClient.bots(channel) }
            val saved = finalBots.single { it.id == bot.id }
            assertEquals(listOf(listing.path), saved.projects)
            assertEquals(false, saved.notify)
            assertEquals(parent.command, saved.command)
            assertEquals(parent.backend, saved.backend)
            assertEquals(parent.connectors, saved.connectors)
            assertEquals(parent.skills, saved.skills)
            assertNull(store.state.value.error)
        } finally {
            clone?.let { id -> runBlocking { channel.call("deleteBot", body("botId" to id)) } }
            channel.close()
        }
    }
}
