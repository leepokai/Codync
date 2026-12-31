package com.codync.android

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.*
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import com.codync.android.core.*
import com.codync.android.design.CardSection
import com.codync.android.design.Text
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.util.concurrent.atomic.AtomicBoolean

class AgentSettingsScreenTest {
    @get:Rule val compose = createComposeRule()
    private val online = AppState(previewComputer, loading = false,
        actualConnection = LinkState.Ready(HostRoute.Direct))

    private val store = previewStore()

    /** The model panel on [backend], its lists read by [load]. */
    @Composable private fun Panel(state: AppState, backend: String, selected: String?, loginProfile: String? = null, taken: Set<String> = emptySet(),
        remove: (() -> Unit)? = null, refreshed: suspend () -> Unit = {}, load: ModelLoad, choose: (String?) -> Unit = {}) =
        ModelPanel(state, store, backend, loginProfile, selected, emptyMap(), { id, _ -> choose(id) }, fast = null, setFast = null, bot = null,
            seats = listOf(LoginSeat(Login(backend, loginProfile), backend)), pickSeat = {}, load = load, taken = taken, remove = remove, refreshed = refreshed)

    private fun listing(load: suspend (String) -> AgentModels): ModelLoad = { id, _, _, _ -> load(id) }

    private fun showing(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    @Test fun hostModelsRetainAnUnknownOverrideAndFoldTheRecommendedDefault() {
        var selected by mutableStateOf<String?>("old-model")
        compose.setContent { Hosted { Panel(online, "agent", selected, load = listing {
            AgentModels(listOf(AgentModel("auto", "Default (recommended)"), AgentModel("host-model", "Host model", "From this agent")))
        }) { selected = it } } }
        compose.waitUntil { showing("Host model") }
        compose.onNodeWithText("old-model").assertIsDisplayed()
        compose.onAllNodesWithText("Default (recommended)").assertCountEquals(1)
        compose.onNodeWithText("Default (recommended)").performClick()
        assertNull(selected)
        compose.onNodeWithText("Host model").performClick()
        assertEquals("host-model", selected)
    }

    @Test fun anotherAgentIsOnlyLookedAtUntilOneOfItsModelsIsPicked() {
        val picks = mutableListOf<Pair<Login, String?>>()
        val seats = listOf(LoginSeat(Login("codex"), "Codex"), LoginSeat(Login("opencode"), "OpenCode"))
        compose.setContent { Hosted {
            ModelPanel(online, store, "codex", null, null, emptyMap(), { _, _ -> error("the running agent's model changed") }, fast = null, setFast = null,
                bot = null, seats = seats, pickModel = { login, model -> picks += login to model.id },
                load = listing { AgentModels(listOf(AgentModel("$it-model", "$it model"))) })
        } }
        compose.waitUntil { showing("codex model") }
        compose.onNodeWithText("Codex").performClick()
        compose.onNodeWithText("OpenCode").performClick()
        compose.waitUntil { showing("opencode model") }
        compose.onNodeWithText("Pick a model to switch to OpenCode.").assertIsDisplayed()
        assertEquals("looking switches nothing", emptyList<Pair<Login, String?>>(), picks)
        compose.onNodeWithText("opencode model").performClick()
        assertEquals(listOf<Pair<Login, String?>>(Login("opencode") to "opencode-model"), picks)
    }

    @Test fun theModelInUseKeepsItsSettingsOnAnotherLoginOfItsAgent() {
        val picks = mutableListOf<Pair<Login, ThreadSetup.Model>>()
        val seats = listOf(LoginSeat(Login("codex"), "Codex", "Home"), LoginSeat(Login("codex", "work"), "Codex", "Work"))
        compose.setContent { Hosted {
            // The agent's own default, saved by its ID, is the row "Default".
            ModelPanel(online, store, "codex", null, "default-id", mapOf("effort" to "high"), { _, _ -> error("the running login's model changed") },
                fast = null, setFast = null, bot = null, seats = seats, pickModel = { login, model -> picks += login to model },
                load = listing { AgentModels(listOf(AgentModel("default-id", "Default (recommended)"), AgentModel("deep", "Deep model"))) })
        } }
        compose.waitUntil { showing("Deep model") }
        compose.onNodeWithText("Codex · Home").performClick()
        compose.onNodeWithText("Work", substring = true).performClick()
        compose.waitUntil { showing("Pick a model to switch to Codex · Work.") }
        compose.onNodeWithText("Default (recommended)").performClick()
        assertEquals(listOf(Login("codex", "work") to ThreadSetup.Model(null, mapOf("effort" to "high"))), picks)
    }

    @Test fun aLateCancelledModelDiscoveryCannotReplaceAnotherAgentsCatalog() {
        var backend by mutableStateOf("old")
        val started = AtomicBoolean(false); val returned = AtomicBoolean(false)
        compose.setContent { Hosted { Panel(online, backend, null, load = listing { id ->
            // sleep-ok: the fake backend answers slowly, which is the product timing under test.
            if (id == "old") withContext(NonCancellable) { started.set(true); delay(600); returned.set(true) }
            AgentModels(listOf(AgentModel(id, "$id advertised model")))
        }) } }
        compose.waitUntil { started.get() }
        compose.runOnUiThread { backend = "new" }
        compose.waitUntil { showing("new advertised model") }
        compose.waitUntil(3_000) { returned.get() }
        compose.waitForIdle()
        compose.onNodeWithText("new advertised model").assertIsDisplayed()
        compose.onNodeWithText("old advertised model").assertDoesNotExist()
    }

    /** Permissions as a settings row draws them, from [botId]'s own list, beside the models the row names. */
    @Composable private fun Permissions(state: AppState, mode: String, loginProfile: String? = null, botId: String? = null, load: ModelLoad) = Column {
        val models = rememberModelCatalog(state, load, "agent", loginProfile, botId)
        Text(models.catalog?.models.orEmpty().joinToString { it.name })
        ModeMenu(mode, models.modeCatalog, outlined = true) {}
    }

    @Test fun aBotsTurboModesStayOutOfTheSharedModelList() {
        val asked = mutableListOf<String?>()
        val state = online.copy(modelLists = mapOf(modelListKey("agent", null) to AgentModels(listOf(AgentModel("gpt", "Shared model")),
            modes = listOf(AgentMode("auto", "Auto")))))
        compose.setContent { Hosted { Permissions(state, "bypassPermissions", botId = "b1") { _, _, _, botId ->
            asked += botId
            AgentModels(listOf(AgentModel("scoped", "Scoped model")), modes = listOf(AgentMode("bypassPermissions", "Turbo")))
        } } }
        compose.waitUntil { showing("Turbo") }
        assertEquals(listOf("b1"), asked)
        compose.onNodeWithText("Shared model").assertIsDisplayed()
    }

    @Test fun anotherLoginProfileListsItsOwnPermissionsModes() {
        var profile by mutableStateOf<String?>(null)
        val asked = mutableListOf<String?>()
        compose.setContent { Hosted { Permissions(online, "plan", loginProfile = profile) { _, login, _, _ ->
            asked += login
            AgentModels(emptyList(), modes = listOf(AgentMode("plan", "${login ?: "main"} plan")))
        } } }
        compose.waitUntil { showing("main plan") }
        compose.runOnUiThread { profile = "pro-7" }
        compose.waitUntil { showing("pro-7 plan") }
        assertEquals(listOf(null, "pro-7"), asked.distinct())
    }

    @Test fun anotherLoginProfileListsItsOwnModels() {
        var profile by mutableStateOf<String?>(null)
        compose.setContent { Hosted { Panel(online, "agent", null, loginProfile = profile,
            load = { id, login, _, _ -> AgentModels(listOf(AgentModel("$id-${login ?: "main"}", "${login ?: "main"} login model"))) }) } }
        compose.waitUntil { showing("main login model") }
        compose.runOnUiThread { profile = "pro-7" }
        compose.waitUntil { showing("pro-7 login model") }
        compose.onNodeWithText("main login model").assertDoesNotExist()
    }

    @Test fun anOfflineModelOverrideRemainsEditableWithoutInventingAProviderList() {
        var selected by mutableStateOf<String?>("my-model")
        compose.setContent { Hosted { Panel(online.copy(actualConnection = LinkState.Connecting), "agent", selected, load = listing {
            fail("Offline must not query models"); AgentModels(emptyList())
        }) { selected = it } } }
        compose.onNodeWithText("my-model").assertIsDisplayed()
        compose.onNodeWithText("Connect to this computer to load its models. You can still enter a model ID.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Search models").performClick()
        compose.onNode(hasSetTextAction()).performTextInput("saved-model")
        compose.onNodeWithText("Model ID").performClick()
        assertEquals("saved-model", selected)
    }

    @Test fun aModelAnotherStepRunsCantBePickedAndTheFallbackIsRemovedAtTheBottom() {
        var selected by mutableStateOf<String?>("small")
        var removed = 0
        compose.setContent { Hosted { Panel(online, "agent", selected, taken = setOf("", "big"), remove = { removed++ }, load = listing {
            AgentModels(listOf(AgentModel("big", "Big"), AgentModel("small", "Small"), AgentModel("tiny", "Tiny")))
        }) { selected = it } } }
        compose.waitUntil { showing("Big") }
        compose.onAllNodesWithText("Already in this list").assertCountEquals(2)
        compose.onNodeWithText("Big").performClick()
        assertEquals("small", selected)
        compose.onNodeWithText("Tiny").performClick()
        assertEquals("tiny", selected)
        compose.onNodeWithText("Remove fallback").performClick()
        assertEquals(1, removed)
    }

    /** The settings' rows of an agent set to run in [mode], whose lists the computer gives through [store]'s state. */
    private fun rows(state: AppState, step: Fallback, bot: Bot? = null, fallbacks: List<Fallback>? = null, mode: String? = "plan") = compose.setContent {
        Hosted {
            val modes = rememberModelCatalog(state, store::agentModels, step.backend, step.loginProfile, bot?.id)
            CardSection { agentSettingsRows(state, store, step, {}, bot, {}, AgentPanelPlace.Agent, RunControls(false, {}, mode, {}, modes, null), fallbacks = fallbacks) }
        }
    }

    @Test fun pullingTheModelPanelAsksAgainForPermissionsThatFailedToLoad() {
        var asked = 0
        compose.setContent { Hosted { Column {
            val modes = rememberModelCatalog(online, { _, _, _, _ ->
                if (++asked == 1) throw java.io.IOException("lost")
                AgentModels(emptyList(), modes = listOf(AgentMode("bypassPermissions", "Turbo")))
            }, "agent", null, "b1")
            ModeMenu("bypassPermissions", modes.modeCatalog, outlined = true) {}
            Panel(online, "agent", null, refreshed = modes::askAgain, load = listing { AgentModels(listOf(AgentModel("gpt", "Shared model"))) })
        } } }
        compose.waitUntil { asked == 1 && showing("Shared model") }
        compose.onNodeWithText("Turbo").assertDoesNotExist()
        compose.onNodeWithText("Shared model").performTouchInput { swipeDown(startY = centerY, endY = centerY + 1200f, durationMillis = 600) }
        compose.waitUntil(5_000) { showing("Turbo") }
        assertEquals(2, asked)
    }

    @Test fun anAgentsRowNamesItsModelAndEffortAndItsPermissionsAreARowOfTheirOwn() {
        val effort = ModelOption("effort", "Effort", kind = "reasoning", values = listOf(ModelOptionValue("low", "Low"), ModelOptionValue("high", "High")), default = "low")
        val state = online.copy(modelLists = mapOf(modelListKey("agent", null) to AgentModels(listOf(AgentModel("big", "Big model", options = listOf(effort))),
            modes = listOf(AgentMode("plan", "Plan")))))
        rows(state, Fallback("agent", model = "big", modelOptions = mapOf("effort" to "high")))
        compose.onNodeWithContentDescription("Custom agent · Big model · High").assertIsDisplayed()
        compose.onNodeWithText("Permissions").assertIsDisplayed()
        compose.onNodeWithText("Plan").assertIsDisplayed()
    }

    @Test fun onAFallbackTheOwnAgentSaysWhyInShortAndNamesTheStepOnlyWhenNoRowIsInUse() {
        val step = Fallback("codex", model = "gpt")
        val bot = Bot("b", "Bot", backend = "claude", agentStep = AgentStep(1, "codex", "gpt"),
            resting = listOf(Resting("claude", System.currentTimeMillis() + 3_600_000, "signedOut")))
        var listed by mutableStateOf(listOf(step))
        compose.setContent { Hosted { CardSection {
            agentSettingsRows(online, store, Fallback("claude"), {}, bot, {}, AgentPanelPlace.Agent, fallbacks = listed)
        } } }
        compose.onNodeWithText("Signed out").assertIsDisplayed()
        compose.onNodeWithContentDescription("Using Codex while Claude Code is signed out").assertIsDisplayed()
        compose.onNodeWithText("Switch back").assertIsDisplayed()
        compose.runOnUiThread { listed = emptyList() }
        compose.onNodeWithText("Signed out · Using Codex").assertIsDisplayed()
    }

    @Test fun aLoginThatCantAnswerSaysWhyInTheModelMenuAndATimeOnlyForAUsageLimit() {
        val later = System.currentTimeMillis() + 3_600_000
        val bot = Bot("b", "Bot", backend = "codex", resting = listOf(Resting("claude", later, "signedOut"),
            Resting("opencode", later, "providerAuth", model = "gateway/glm"), Resting("gemini", later, "usageLimit")))
        val seats = listOf("codex" to "Codex", "claude" to "Claude Code", "opencode" to "OpenCode", "gemini" to "Gemini CLI")
            .map { (id, name) -> LoginSeat(Login(id), name) }
        compose.setContent { Hosted {
            ModelPanel(online, store, "codex", null, null, emptyMap(), { _, _ -> }, fast = null, setFast = null, bot = bot, seats = seats,
                pickSeat = {}, seatNote = seatNotes(bot), load = listing { AgentModels(listOf(AgentModel("gpt", "GPT"))) })
        } }
        compose.waitUntil { showing("GPT") }
        compose.onNodeWithText("Codex").performClick()
        compose.waitUntil { showing("Claude Code") }
        compose.onNodeWithText("Signed out").assertIsDisplayed()
        compose.onNodeWithText("gateway/glm · Provider refused").assertIsDisplayed()
        compose.onAllNodesWithText("Resets", substring = true).assertCountEquals(1)
    }

    @Test fun hostFolderBrowsingFiltersLocallyDrillsInAndSelectsTheAuthoritativeDirectory() {
        var chosen: String? = null
        val requests = mutableListOf<String?>()
        compose.setContent { Hosted { FolderPicker("/home", true, "Fixture computer", load = { path ->
            requests.add(path)
            if (path == "/home/Repo") DirListing("/home/Repo", "/home", true, emptyList(), recent = emptyList())
            else DirListing("/home", "/", false, listOf(DirItem("Repo", "/home/Repo", true), DirItem("Other", "/home/Other")), recent = emptyList())
        }, select = { it }) { chosen = it } } }
        compose.waitUntil { compose.onAllNodesWithText("Browse other folders").fetchSemanticsNodes().size == 1 }
        compose.onNodeWithText("Search recent workspaces").assertDoesNotExist()
        compose.onNodeWithText("Browse other folders").performClick()
        compose.waitUntil { compose.onAllNodesWithText("Repo").fetchSemanticsNodes().size == 1 }
        compose.onNode(hasSetTextAction()).performTextInput("repo")
        compose.onNodeWithText("Other").assertDoesNotExist()
        assertEquals(listOf(null, "/home"), requests)
        compose.onNodeWithText("Repo").performClick()
        compose.waitUntil { requests.lastOrNull() == "/home/Repo" }
        compose.onNodeWithText("Use this folder").performClick()
        compose.waitUntil { chosen == "/home/Repo" }
        assertEquals(listOf(null, "/home", "/home/Repo"), requests)
        compose.onNodeWithContentDescription("Parent folder").performClick()
        compose.waitUntil { compose.onAllNodesWithText("Other").fetchSemanticsNodes().size == 1 }
        compose.onNodeWithText("Use this folder").performClick()
        compose.waitUntil { chosen == "/home" }
    }

    @Test fun anUnavailableOrOfflineFolderShowsWhyWithoutOfferingIt() {
        val online = mutableStateOf(true)
        var loads = 0
        compose.setContent { Hosted { FolderPicker("/missing", online.value, "Fixture computer", load = { loads++; throw java.io.IOException("This folder no longer exists.") }, select = { fail("Unavailable folder must not be selected"); it }) {
            fail("A folder that failed to load can't be chosen")
        } } }
        compose.waitUntil { compose.onAllNodesWithText("This folder no longer exists.").fetchSemanticsNodes().size == 1 }
        compose.onNodeWithText("Use this folder").assertIsNotEnabled()
        compose.runOnUiThread { online.value = false }
        compose.onNodeWithText("Connect to this computer to browse its folders.").assertIsDisplayed()
        assertEquals(1, loads)
    }
}
