package com.codync.android

import android.graphics.Bitmap
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.*
import com.codync.android.design.AvatarPalette
import com.codync.android.design.LocalDismissModal
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import java.io.File

/** Read-only UI fixtures for the bot settings and the New bot / New group chat dialogs: no test taps Save or Create, so production bots are never changed. */
class BotEditorTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val store = previewStore(Computer("fixture", "Fixture computer", "fixture-key"))
    private val scout = BotDraft(id = "fixture", name = "Scout", avatarShape = "blob", avatarColor = "blue")

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun settingsShowTheAvatarFirstAndTheAgentPickerOffersACustomCommand() {
        var closed = false
        render(scout, close = { closed = true })
        compose.onNodeWithText("Settings").assertIsDisplayed()
        compose.onNodeWithContentDescription("Save").assertIsEnabled()
        // The Avatar row unfolds the picker.
        compose.onNodeWithContentDescription("Edit Bot avatar").performClick()
        compose.onNodeWithContentDescription("blob shape").assertIsSelected()
        compose.onNodeWithContentDescription("cloud shape").performClick().assertIsSelected()
        compose.onNodeWithContentDescription("blob shape").assertIsNotSelected()
        compose.onNodeWithContentDescription("Green").performScrollTo().performClick().assertIsSelected()
        val name = compose.onNode(hasSetTextAction() and hasText("Scout")).performScrollTo().assertIsDisplayed()
        snapshot("bot-editor-settings-preview.png")
        name.performTextReplacement("")
        compose.onNodeWithContentDescription("Save").assertIsNotEnabled()
        // The agent row ("Claude · Default") opens the model panel; the agent at its top opens the agents.
        compose.onNodeWithContentDescription("Claude · Default").performScrollTo().performClick()
        compose.onNodeWithText("Changing the model starts a new agent session. Chat history is kept.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Agent").performClick()
        compose.onNodeWithText("Codex (not installed)").assertIsDisplayed()
        compose.onNodeWithText("Custom command").performClick()
        compose.onNode(hasSetTextAction() and hasText("ACP command", substring = true)).performTextInput("my-agent --acp")
        compose.onNodeWithText("my-agent --acp").assertIsDisplayed()
        compose.onNodeWithContentDescription("Agent").performClick()
        compose.onNodeWithText("Codex (not installed)").performClick()
        compose.onNodeWithText("Install Codex on your computer.").assertIsDisplayed()
        compose.onNode(hasSetTextAction() and hasText("ACP command", substring = true)).assertDoesNotExist()
        compose.cancelDialog()
        compose.onNodeWithContentDescription("Codex (not installed) · Default").assertIsDisplayed()
        compose.onNodeWithContentDescription("Close").performClick()
        assertTrue(closed)
    }

    @Test fun aNewBotIsItsFaceAndAnOptionalName() {
        compose.setContent { Hosted { NewBotView(fixture(), store) } }
        compose.onNodeWithText("New bot").assertIsDisplayed()
        compose.onNode(hasSetTextAction() and hasText("Name your bot")).assertIsDisplayed().assertIsFocused()
        compose.onNodeWithContentDescription("Create").assertIsEnabled()
        compose.onNodeWithContentDescription("Agent: Claude").assertDoesNotExist()
        compose.onNodeWithContentDescription("teardrop shape").performClick().assertIsSelected()
        compose.onNodeWithContentDescription("Gray").performClick().assertIsSelected()
        // Every shape and color shows at once: the grids wrap instead of scrolling sideways.
        (AvatarPalette.shapes.map { "$it shape" } + AvatarPalette.colors.keys.map { it.replaceFirstChar(Char::uppercase) })
            .forEach { compose.onNodeWithContentDescription(it).assertIsDisplayed() }
        snapshot("new-bot-preview.png")
    }

    @Test fun anOfflineNewBotCannotBeCreated() {
        compose.setContent { Hosted { NewBotView(fixture().copy(actualConnection = LinkState.Connecting), store) } }
        compose.onNodeWithContentDescription("Create").assertIsNotEnabled()
        compose.onNodeWithText("Connect this computer to create the bot.").assertIsDisplayed()
    }

    @Test fun aNewGroupIsNamedAfterThePickedBotsUntilNamed() {
        val reviewer = "Reviewer of the apps and the site"
        val bots = listOf(Bot("a", "Scout", avatarShape = "blob"), Bot("b", reviewer, avatarShape = "hex"))
        compose.setContent { Hosted { NewGroupView(listOf(fixture().copy(bots = bots) to store)) } }
        compose.onNodeWithText("New group chat").assertIsDisplayed()
        compose.onNodeWithContentDescription("Create").assertIsNotEnabled()
        // The bots come first: the keyboard stays down until the name is tapped.
        compose.onNode(hasSetTextAction() and hasText("Name your group")).assertIsDisplayed().assertIsNotFocused()
        val before = compose.onNodeWithContentDescription(reviewer).getUnclippedBoundsInRoot()
        compose.onNodeWithContentDescription("Scout").performClick().assertIsSelected()
        compose.onNodeWithContentDescription(reviewer).performClick().assertIsSelected()
        compose.onNode(hasSetTextAction() and hasText("Scout, $reviewer")).assertIsDisplayed()
        assertEquals("no row moves as bots are picked", before, compose.onNodeWithContentDescription(reviewer).getUnclippedBoundsInRoot())
        compose.onNodeWithContentDescription("Create").assertIsEnabled()
        compose.onNodeWithContentDescription("Scout").performClick().assertIsNotSelected()
        snapshot("new-group-preview.png")
    }

    @Test fun whyANewGroupWasNotCreatedStaysUnderTheTitle() {
        val why = "a group needs at least one bot"
        compose.setContent { Hosted { NewGroupView(listOf(fixture().copy(bots = List(30) { Bot("$it", "Bot $it") }, error = why) to store)) } }
        val name = compose.onNode(hasSetTextAction()).assertIsDisplayed()
        val line = compose.onNodeWithText(why).assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue("under the title", compose.onNodeWithText("New group chat").getUnclippedBoundsInRoot().bottom <= line.top)
        assertTrue("over the name", line.bottom <= name.getUnclippedBoundsInRoot().top)
        compose.onNodeWithContentDescription("Bot 29").performScrollTo().assertIsDisplayed()
        name.assertIsNotDisplayed()
        assertEquals("the rows scroll under it", line, compose.onNodeWithText(why).assertIsDisplayed().getUnclippedBoundsInRoot())
    }

    @Test fun aNewGroupWithoutBotsSaysToCreateOneFirst() {
        compose.setContent { Hosted { NewGroupView(listOf(fixture() to store)) } }
        compose.onNodeWithText("No bots yet. Create a bot first.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Create").assertIsNotEnabled()
    }

    @Test fun workspaceUsesAMenuWhileNotificationsAndPluginsUseRealSwitches() {
        val plugins = PluginListing(listOf(InstalledConnector("git", "GitHub", kind = "local", command = "git-server")),
            listOf(InstalledSkill("review", "Review changes", "Review before pushing", "local", "/skills/review.md")))
        render(scout.copy(cwd = "/home/Project", notify = null), fixture().copy(plugins = plugins))
        compose.onNodeWithText("This project is the default starting folder. The bot can work elsewhere when you ask.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Workspace").performClick()
        compose.onNodeWithText("Own folder").performClick()
        compose.onNodeWithText("This bot has its own space for files. It can work in other folders when you ask.").assertIsDisplayed()
        toggle("Notifications").performScrollTo().assertIsOn().performClick().assertIsOff()
        toggle("Use the computer").performScrollTo().assertIsOff()
        // Connectors start off until picked, as on the iPhone.
        toggle("GitHub").performScrollTo().assertIsOff().performClick().assertIsOn()
        toggle("Review changes").performScrollTo().assertIsOff().performClick().assertIsOn()
        compose.onNodeWithContentDescription("Workspace").performScrollTo().performClick()
        compose.onNodeWithText("Choose project folder…").performClick()
        compose.onNodeWithText("Choose workspace").assertIsDisplayed()
    }

    @Test fun worktreePerThreadShowsOnlyForAProjectInAGitRepository() {
        val project = Bot("fixture", cwd = "/home/Project", gitRepo = true, threadWorktrees = true)
        var saved by mutableStateOf(project)
        compose.setContent { Hosted { BotEditor(fixture().copy(bots = listOf(saved)), scout.copy(threadWorktrees = true), store) } }
        toggle("Worktree per thread").performScrollTo().assertIsOn()
        // The bot's own folder is a repository too, where all its work stays: no switch there.
        saved = project.copy(cwd = "/data/bots/fixture/workspace", managedWorkspace = true)
        toggle("Worktree per thread").assertDoesNotExist()
    }

    @Test fun permissionsListTheAgentsOwnModesWithTheirWords() {
        val claude = AgentModels(emptyList(), modes = listOf(AgentMode("auto", "Auto", "Claude handles permission decisions"),
            AgentMode("default", "Manual", "Always ask before making changes"), AgentMode("plan", "Plan")))
        var draft by mutableStateOf(scout)
        compose.setContent { Hosted {
            ModeMenu(draft.mode, claude, outlined = true) { draft = draft.copy(mode = it) }
        } }
        // The control lists the agent's modes with their words, nothing Codync adds.
        permissions("Auto").performClick()
        compose.onNodeWithText("Claude handles permission decisions").assertIsDisplayed()
        compose.onNodeWithText("Approve automatically").assertDoesNotExist()
        compose.onNodeWithText("Manual").performClick()
        assertEquals("default", draft.mode)
        permissions("Manual").assertIsDisplayed()
    }

    @Test fun anAgentWithoutModesOffersAskMeAndApproveAutomatically() {
        val plain = AgentModels(emptyList(), modes = listOf(AgentMode("ask", "Ask me", "You'll get an approval card and a notification whenever the agent asks."),
            AgentMode("approveAll", "Approve automatically", "Tool requests are approved automatically. Your agent's own settings still apply.")))
        var draft by mutableStateOf(scout.copy(backend = "custom", mode = null))
        compose.setContent { Hosted {
            ModeMenu(draft.mode, plain, outlined = true) { draft = draft.copy(mode = it) }
        } }
        permissions("Ask me").performClick()
        compose.onNodeWithText("Approve automatically").performClick()
        assertEquals("approveAll", draft.mode)
    }

    @Test fun offlineSettingsDisableSavingButKeepTheModelEditable() {
        render(scout.copy(model = "old-model"), fixture().copy(actualConnection = LinkState.Connecting))
        compose.onNodeWithContentDescription("Save").assertIsNotEnabled()
        compose.onNodeWithText("Reconnect to this computer to save settings.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Claude · old-model").performScrollTo().performClick()
        compose.onNodeWithText("Connect to this computer to load its models. You can still enter a model ID.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Search models").performClick()
        compose.onNode(hasSetTextAction() and hasText("Search or enter a model ID")).performTextInput("my-model")
        compose.onNodeWithText("Model ID").performClick()
        compose.onNodeWithText("my-model").assertIsDisplayed()
    }

    @Test fun pluginTogglesKeepUnknownSavedIdsWhileSwitchingInstalledOnes() {
        var selection by mutableStateOf(listOf("missing-skill"))
        compose.setContent { Hosted { PluginToggles("Skills", "No skills yet.",
            listOf(Triple("installed-skill", "Fixture skill", "From the fixture")), selection, { selection = it }) } }
        toggle("Fixture skill").assertIsOff().performClick().assertIsOn()
        assertEquals(listOf("missing-skill", "installed-skill"), selection)
        toggle("Fixture skill").performClick().assertIsOff()
        assertEquals(listOf("missing-skill"), selection)
        compose.onNodeWithText("No skills yet.").assertDoesNotExist()
    }

    /** The permission control showing [mode]. */
    private fun permissions(mode: String) = compose.onNode(hasContentDescription("Permissions") and
        SemanticsMatcher.expectValue(androidx.compose.ui.semantics.SemanticsProperties.StateDescription, mode))

    private fun render(draft: BotDraft, state: AppState = fixture(), close: () -> Unit = {}) {
        compose.setContent { Hosted { CompositionLocalProvider(LocalDismissModal provides close) { BotEditor(state, draft, store) } } }
    }

    private fun toggle(title: String) = compose.onNode(hasText(title) and isToggleable())

    private fun fixture(): AppState = AppState(Computer("fixture", "Fixture computer", "fixture-key"), loading = false,
        actualConnection = LinkState.Ready(HostRoute.Direct), plugins = PluginListing(emptyList(), emptyList()), hello = buildJsonObject {
            put("backends", buildJsonArray {
                add(buildJsonObject { put("id", "claude"); put("name", "Claude"); put("available", true) })
                add(buildJsonObject { put("id", "codex"); put("name", "Codex"); put("available", false); put("installHint", "Install Codex on your computer.") })
            })
            put("screen", buildJsonObject { put("enabled", true) })
        }, screen = ScreenState(enabled = true, computerUse = true))

    private fun snapshot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") != "true") return
        val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        File(context.cacheDir, name).outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
