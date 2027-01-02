package com.codync.android

import android.graphics.Bitmap
import android.os.Build
import android.view.KeyEvent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.*
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import com.codync.android.design.CodyncSheet
import com.codync.android.design.LocalTabShown
import com.codync.android.design.SearchField
import com.codync.android.design.Text
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import java.io.File

/** The real root's sheets and Android Back dispatch, on read-only fixtures. */
class ScreenPresentationTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val bot = Bot("presentation-fixture", "Scout")
    private val computer = Computer("fixture-computer-00001", "Fixture computer", "fixture-key")
    private val state = AppState(computer, contextId = "presentation-fixture", loading = false, rosterLoaded = true, bots = listOf(bot))
    private val computers = mapOf(computer.id to state)
    private fun fixture() = AccountContext(contextId = "presentation-fixture", loading = false, setupComplete = true, computers = listOf(computer),
        account = AccountState(ready = true, configured = true, multiple = true, userId = "fixture-account",
            accounts = listOf(SavedAccount("fixture-account", "fixture-session", "alex@example.test", null))))

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun backLeavesTheAccountSheetsPagesBeforeTheSheet() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(fixture(), computers, accounts) } }
        compose.openBotList()
        compose.onNodeWithContentDescription("Account").performClick()
        compose.onNodeWithText("Account").assertIsDisplayed()
        snapshot("account-sheet")
        compose.onNodeWithText("Settings").performClick()
        compose.onNodeWithText("App language").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Pair a computer").assertDoesNotExist()
        back()
        compose.onNodeWithText("App language").assertDoesNotExist()
        compose.onNodeWithText("Computers").performClick()
        compose.onNodeWithText("Pair a computer").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithText("Pair a computer").assertDoesNotExist()
        compose.onNodeWithText("Account").assertIsDisplayed()
        back()
        compose.onNodeWithText("Account").assertDoesNotExist()
        compose.onNodeWithText(bot.name).assertIsDisplayed()
    }

    @Test fun aLinkClosesTheAccountSheetItWouldOpenUnder() = compose.withPreviewAccounts(computer) { accounts ->
        val context = mutableStateOf(fixture())
        // It can start a thread, so the tab doesn't wait for it to say so.
        val said = state.copy(hello = buildJsonObject { put("startThread", true) })
        compose.setContent { Hosted { CodyncApp(context.value, mapOf(computer.id to said), accounts) } }
        compose.openBotList()
        compose.onNodeWithContentDescription("Account").performClick()
        compose.onNodeWithText("Settings").performClick()
        compose.onNodeWithText("Show status").assertIsDisplayed()
        compose.runOnUiThread { context.value = context.value.copy(navigationRequest = 1, navigationPage = LinkPage.Threads) }
        compose.onNodeWithText("Show status").assertDoesNotExist()
        compose.onNode(tab("Threads")).assertIsSelected()
        // Opened again, there from the thread list, the sheet starts at its first page.
        compose.onNodeWithTag("open-drawer").performClick()
        compose.onNodeWithContentDescription("Account").performClick()
        compose.onNodeWithText("Scan a computer's code").assertIsDisplayed()
    }

    @Test fun backClosesTheComputersOneLayerAtATime() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(fixture(), computers, accounts) } }
        compose.computerAction("Manage computers")
        compose.onNodeWithText("Computer management").assertIsDisplayed()
        compose.onNodeWithText("Pair a computer").performScrollTo().performClick()
        compose.onNodeWithText("Install Codync", substring = true).assertIsDisplayed()
        back()
        compose.onNodeWithText("Install Codync", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Pair a computer").assertIsDisplayed()
        back()
        compose.onNodeWithText("Computer management").assertDoesNotExist()
        compose.onNodeWithText(bot.name).assertIsDisplayed()
    }

    @Test fun closingTheEditorDropsItsDraftAndANewGenerationRetiresIt() = compose.withPreviewAccounts(computer) { accounts ->
        val state = mutableStateOf(fixture())
        compose.setContent { Hosted { CodyncApp(state.value, computers, accounts) } }
        compose.rosterAction(bot.name, "Edit profile")
        compose.onNodeWithContentDescription("Save").assertIsNotEnabled()
        compose.onNode(hasSetTextAction() and hasText(bot.name)).performTextReplacement("Discard this draft")
        snapshot("bot-settings-sheet")
        compose.closeSheet()
        compose.onNodeWithContentDescription("Save").assertDoesNotExist()
        compose.rosterAction(bot.name, "Edit profile")
        compose.onNode(hasSetTextAction() and hasText(bot.name)).assertIsDisplayed()
        compose.runOnUiThread { state.value = state.value.copy(generation = state.value.generation + 1) }
        compose.onNodeWithContentDescription("Save").assertDoesNotExist()
    }

    @Test fun aNewGenerationClosesTheBotList() = compose.withPreviewAccounts(computer) { accounts ->
        val state = mutableStateOf(fixture())
        compose.setContent { Hosted { CodyncApp(state.value, computers, accounts) } }
        compose.openBotList()
        compose.onNodeWithTag("close-drawer").assertIsDisplayed()
        compose.runOnUiThread { state.value = state.value.copy(generation = state.value.generation + 1) }
        compose.onNodeWithTag("close-drawer").assertDoesNotExist()
    }

    @Test fun onlyABotsTouchAndHoldMenuStartsANewSession() = compose.withPreviewAccounts(computer) { accounts ->
        val group = Bot("presentation-group", "Crew", kind = "group", members = listOf(bot.id))
        val withGroup = mapOf(computer.id to state.copy(bots = listOf(bot, group)))
        compose.setContent { Hosted { CodyncApp(fixture(), withGroup, accounts) } }
        compose.rosterAction(bot.name, "New session")
        compose.onNodeWithText("Start a new session?").assertIsDisplayed()
        compose.cancelDialog()
        compose.onNodeWithText("Start a new session?").assertDoesNotExist()
        // Confirmed, it asks this bot's computer for a new session (and waits for the link, as nothing links a preview).
        val store = requireNotNull(accounts.store(computer.id))
        compose.rosterAction(bot.name, "New session")
        compose.onNodeWithText("New session").performClick()
        compose.onNodeWithText("Start a new session?").assertDoesNotExist()
        compose.waitUntil(5_000) { "newSession:" + bot.id in store.state.value.busy }
        // A group has no agent session of its own.
        compose.rosterActions(group.name)
        compose.onNodeWithText("Edit group").assertIsDisplayed()
        compose.onNodeWithText("New session").assertDoesNotExist()
    }

    @Test fun aTapInsideASheetKeepsItOpenAndItsWordsStayTheirOwnElementUntilATapOnTheDimClosesIt() {
        var closed = 0
        compose.setContent {
            Hosted { CodyncSheet(true, { closed++ }, fitted = true) { Text("Just words", Modifier.padding(40.dp)) } }
        }
        // Words in a sheet are read on their own: the sheet is no button that takes them in.
        compose.onNode(hasText("Just words") and !hasClickAction()).assertIsDisplayed().performClick()
        compose.runOnIdle { assertEquals(0, closed) }
        compose.onRoot().performTouchInput { click(topCenter + Offset(0f, 40f)) }
        compose.runOnIdle { assertEquals(1, closed) }
    }

    /** As on the iPhone: the keyboard would cover half of the sheet. One whose own field asks for it keeps it. */
    @Test fun aSheetTakesTheKeyboardFromTheFieldUnderIt() {
        val open = mutableStateOf(false)
        val asks = mutableStateOf(false)
        compose.setContent {
            Hosted {
                SearchField("", {})
                CodyncSheet(open.value, { open.value = false }, fitted = true) { if (asks.value) SearchField("", {}, autoFocus = true) else Text("Just words") }
            }
        }
        val fields = compose.onAllNodes(hasSetTextAction())
        fields[0].performClick().assertIsFocused()
        compose.runOnUiThread { open.value = true }
        compose.onNodeWithText("Just words").assertIsDisplayed()
        fields[0].assertIsNotFocused()
        compose.runOnUiThread { open.value = false }
        compose.onNodeWithText("Just words").assertDoesNotExist()
        compose.runOnUiThread { asks.value = true; open.value = true }
        fields[1].assertIsFocused()
    }

    @Test fun aSheetClosesAsTheTabItIsInHides() {
        val shown = mutableStateOf(true)
        val open = mutableStateOf(true)
        compose.setContent {
            Hosted {
                CompositionLocalProvider(LocalTabShown provides shown.value) {
                    CodyncSheet(open.value, { open.value = false }, fitted = true) { Text("Just words") }
                }
            }
        }
        compose.onNodeWithText("Just words").assertIsDisplayed()
        // A link shows another tab.
        compose.runOnUiThread { shown.value = false }
        compose.onNodeWithText("Just words").assertDoesNotExist()
    }

    @Test fun aThreadsCameraClosesAsItsTabHidesAndLeavesBackToTheTabInFront() {
        CameraStandIn.launch("photo")
        try {
            val shown = mutableStateOf(true)
            val connected = state.copy(connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
            val store = previewStore(computer)
            var backs = 0
            compose.setContent {
                Hosted {
                    BackHandler { backs++ }
                    CompositionLocalProvider(LocalTabShown provides shown.value) {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
                            ThreadComposer(connected, store, "camera-fixture", takesFiles = true, accessory = {}) { _, _ -> }
                        }
                    }
                }
            }
            compose.onNodeWithContentDescription("Add files").performClick()
            compose.onNodeWithText("Camera").performClick()
            compose.onNodeWithContentDescription("Close camera").assertIsDisplayed()
            // A notification opens a bot's chat, on another tab, and Back comes once that is drawn.
            compose.runOnIdle { shown.value = false }
            compose.waitForIdle()
            back()
            compose.runOnIdle { assertEquals("the tab in front takes Back", 1, backs) }
            compose.runOnUiThread { shown.value = true }
            compose.onNodeWithContentDescription("Close camera").assertDoesNotExist()
            compose.onNodeWithContentDescription("Add files").assertIsDisplayed()
        } finally { CameraStandIn.launch("") }
    }

    @Test fun largeTextKeepsSettingsActionsAndCompactOptionsWithinTheSheet() {
        val draft = BotDraft(id = bot.id, name = bot.name, cwd = "/projects/A-long-project-name")
        val store = previewStore(computer)
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 1.5f)) {
                Hosted { CodyncSheet(true, {}) { BotEditor(state, draft, store) } }
            }
        }
        val title = compose.onNodeWithText("Settings").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val save = compose.onNodeWithContentDescription("Save").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val close = compose.onNodeWithContentDescription("Close").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        assertTrue(title.right < save.left && save.right <= close.left)
        val screen = compose.onRoot().fetchSemanticsNode().boundsInRoot
        // The agent row reads "<agent> · <model>"; the Workspace picker says its name and value.
        listOf(hasContentDescription("· Default", substring = true), hasContentDescription("Workspace", substring = true)).forEach { matcher ->
            val row = compose.onNode(matcher).performScrollTo().assertIsDisplayed().fetchSemanticsNode().boundsInRoot
            assertTrue(row.left >= screen.left && row.right <= screen.right)
        }
        compose.onNode(hasText("Notifications") and isToggleable()).performScrollTo().assertIsOn().performClick().assertIsOff()
        snapshot("bot-settings-large-text")
    }

    private fun back() = InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
    private fun snapshot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") != "true") return
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val screenshot = instrumentation.uiAutomation.takeScreenshot()
        File(instrumentation.targetContext.cacheDir, "$name.png").outputStream().use { screenshot.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
