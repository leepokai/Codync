package com.codync.android

import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import com.codync.android.core.*
import com.codync.android.design.AppLanguage
import com.codync.android.design.LocalAppLanguage
import com.codync.android.design.LocalPhrases
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import java.io.IOException

/**
 * The page of a new group chat for the user's three made-up computers: Mini and Book in one network, Work in another one
 * (docs/features/groups-across-computers/making-one.md). What it asks the computer for is in `NewGroupPlanTest`.
 */
class NewGroupComputersTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val rows get() = computers.flatMap { at -> at.bots.map { "${it.name}, ${at.computer.name}" } }
    private var computers by mutableStateOf(listOf(
        computer("Mini", "home", listOf("Scout", "Writer"), other("Book")),
        computer("Book", "home", listOf("Scout", "Tests"), other("Mini")),
        computer("Work", "work", listOf("Deploy")),
    ))
    private lateinit var stores: Map<String, AppStore>
    private val create get() = compose.onNodeWithContentDescription("Create")

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun aNewGroupGoesToAComputerThatOneOfItsBotsIsOnAndItsMenuHasOnlyThose() {
        show()
        compose.onNodeWithText("Pick a bot first").assertIsDisplayed()
        create.assertIsNotEnabled()
        val before = places()
        row("Scout, Book").performScrollTo().performClick().assertIsSelected()
        worksOn("Book")
        compose.onNodeWithContentDescription("Computer: Book").assertDoesNotExist()
        for (bot in listOf("Writer, Mini", "Scout, Mini")) row(bot).performScrollTo().performClick().assertIsSelected()
        // The first one picked stays the default.
        worksOn("Book")
        openMenu("Book")
        compose.onNode(choice("Book")).assertIsSelected()
        compose.onNode(choice("Work")).assertDoesNotExist()
        compose.onNode(choice("Mini")).performClick()
        worksOn("Mini")
        create.assertIsEnabled()
        assertEquals("no row moved", before, places())

        // With Mini's bots gone again, so is the choice of it.
        for (bot in listOf("Writer, Mini", "Scout, Mini")) row(bot).performScrollTo().performClick().assertIsNotSelected()
        worksOn("Book")
        compose.onNodeWithContentDescription("Computer: Book").assertDoesNotExist()
    }

    @Test fun aBotWhoseComputerSharesNoNetworkWithThePickedOnesLeadsToWhyUntilNobodyIsPicked() {
        val why = "Mini and Work aren't in the same network. Set it up on a computer: Codync → Settings → Network"
        computers = listOf(computer("Mini", "home", listOf("Scout")), computer("Work", "work", List(20) { "Bot $it" }))
        show()
        row("Scout, Mini").performClick()
        row("Bot 0, Work, $why").performScrollTo()
        compose.onNodeWithText(why, substring = true).assertIsNotDisplayed()
        row("Bot 0, Work, $why").performClick().assertIsNotSelected()
        compose.onNodeWithText(why, substring = true).assertIsDisplayed()

        row("Scout, Mini").performScrollTo().performClick()
        compose.onNodeWithText(why, substring = true).assertDoesNotExist()
        row("Bot 0, Work").performScrollTo().performClick().assertIsSelected()
        worksOn("Work")
    }

    @Test fun aComputerThatFallsAsleepOrDisownsAnotherUnpicksNothingAndMovesNoRow() {
        show()
        for (bot in listOf("Scout, Book", "Writer, Mini")) row(bot).performScrollTo().performClick()
        create.assertIsEnabled()
        val before = places()
        fun stays() {
            for (bot in listOf("Scout, Book", "Writer, Mini")) row(bot).assertIsSelected()
            assertEquals("no row moved", before, places())
        }

        // Mini's host started again, and has heard nothing from Book since: offline, not a stranger.
        val away = other("Book").copy(online = false, agents = emptyList())
        change("Book") { it.copy(actualConnection = LinkState.ComputerOffline(null)) }
        change("Mini") { it.says(away) }
        worksOn("Mini")
        openMenu("Mini")
        compose.onNode(choice("Book (offline)")).assertIsNotEnabled()
        compose.cancelDialog()
        stays()
        change("Mini") { it.copy(actualConnection = LinkState.ComputerOffline(null)) }
        compose.onNodeWithText("Connect Book to create the group.").assertExists()
        create.assertIsNotEnabled()
        stays()

        // Both are back, and Mini no longer takes Book for the user's own.
        for (name in listOf("Book", "Mini")) change(name) { it.copy(actualConnection = LinkState.Ready(HostRoute.Direct)) }
        change("Mini") { it.says(other("Book").copy(own = false)) }
        compose.onNodeWithText("Sign in to the same account on Mini and Book, and turn on Reach from anywhere on both.").assertExists()
        create.assertIsNotEnabled()
        stays()
        change("Mini") { it.says(other("Book")) }
        worksOn("Book")
        create.assertIsEnabled()
        stays()
    }

    @Test fun longNamesAreWrittenOutInTheLargestTextAndNoRowMoves() {
        val (mini, book) = "Mini on the kitchen table in the city" to "Mini on the kitchen table at the sea"
        val bots = listOf("Release coordination for both phones", "Release coordination for the desktop")
        computers = listOf(computer(mini, "home", listOf(bots[0]), other(book)), computer(book, "home", listOf(bots[1]), other(mini)))
        show(textScale = 2f)
        for (name in bots + mini + book) assertWrittenOut(name)
        val before = places()
        // The first alone, both, the second alone, nobody.
        for (bot in rows + rows) {
            row(bot).performScrollTo().performClick()
            assertEquals("no row moved", before, places())
        }
    }

    @Test fun aNameThatIsAWordOfTheAppsIsNotTranslated() {
        computers = listOf(computer("Mini", "home", listOf("Builder"), other("Work")), computer("Work", "home", listOf("Tests"), other("Mini")))
        show(german = mapOf("Name your group" to "Gruppe benennen", "Builder" to "Entwickler", "Work" to "Arbeit"))
        compose.onNode(hasSetTextAction()).assertTextContains("Gruppe benennen")
        for (bot in rows) row(bot).performScrollTo().performClick()
        compose.onNode(hasSetTextAction()).assertTextContains("Builder, Tests")
        row("Tests, Work").performClick()
        compose.onNode(hasSetTextAction()).assertTextContains("Builder")
        row("Tests, Work").performClick()
        openMenu("Mini")
        compose.onNode(choice("Work")).performClick()
        worksOn("Work")
        compose.onNodeWithContentDescription("Computer: Work").assertExists()
    }

    @Test fun whyTheGroupWasNotMadeStaysUnderTheTitleAndNothingElseThatWentWrong() {
        val why = "a group needs at least one bot"
        val another = "Couldn't read the file."
        computers = listOf(computer("Mini", "home", List(30) { "Bot $it" }), computer("Work", "work", listOf("Deploy")))
        show()
        // Something of Work's own fails while the page is open.
        stores.getValue("Work").showError(IOException(another))
        change("Work") { it.copy(error = another) }
        row("Bot 0, Mini").performClick()
        create.performClick()
        change("Mini") { it.copy(error = why) }

        val name = compose.onNode(hasSetTextAction()).assertIsDisplayed()
        val line = compose.onNodeWithText(why).assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue("under the title", compose.onNodeWithText("New group chat").getUnclippedBoundsInRoot().bottom <= line.top)
        assertTrue("over the name", line.bottom <= name.getUnclippedBoundsInRoot().top)
        row("Bot 29, Mini").performScrollTo().assertIsDisplayed()
        name.assertIsNotDisplayed()
        assertEquals("the rows scroll under it", line, compose.onNodeWithText(why).assertIsDisplayed().getUnclippedBoundsInRoot())

        compose.onNodeWithText(another).assertDoesNotExist()
        assertEquals("it waits for the page to close", another, stores.getValue("Work").state.value.error)
    }

    /** The room is for the line that comes as the computer goes. In a large text it would stand empty over a quarter of the screen. */
    @Test fun aComputersNameKeepsRoomForItsNoteButInALargeText() {
        val note = "Asked once Book is back"
        compose.setContent {
            Hosted {
                Column {
                    for (scale in listOf(1f, 2f)) CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, scale)) {
                        Box(Modifier.testTag("there $scale")) { CandidatesHeading("Book", cloud = false, note) }
                        Box(Modifier.testTag("away $scale")) { CandidatesHeading("Book", cloud = false, note, away = true) }
                        Box(Modifier.testTag("bare $scale")) { CandidatesHeading("Book", cloud = false) }
                    }
                }
            }
        }
        fun tall(heading: String) = compose.onNodeWithTag(heading).fetchSemanticsNode().size.height
        assertEquals("no row moves as it comes", tall("away 1.0"), tall("there 1.0"))
        assertEquals("nothing stands empty", tall("bare 2.0"), tall("there 2.0"))
        assertTrue(tall("away 2.0") > tall("there 2.0"))
    }

    private fun show(textScale: Float = 1f, german: Map<String, String> = emptyMap()) {
        stores = computers.associate { it.computer.id to previewStore(it.computer) }
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, textScale),
                LocalAppLanguage provides if (german.isEmpty()) AppLanguage.En else AppLanguage.De, LocalPhrases provides german) {
                Hosted { NewGroupView(computers.map { it to stores.getValue(it.computer.id) }) }
            }
        }
    }

    private fun computer(name: String, network: String, bots: List<String>, vararg others: NetworkComputer): AppState {
        val agents = bots.map { NetworkAgent(it.lowercase(), it, kind = "codync", bot = "$name-$it") }
        val joined = NetworkInfo(network, key = "key-$network", name = network, computer = name,
            computers = listOf(NetworkComputer(name, me = true, online = true, agents = agents)) + others)
        return AppState(Computer(name, name, "fixture-$name"), loading = false, actualConnection = LinkState.Ready(HostRoute.Direct),
            bots = bots.map { Bot("$name-$it", it) }, hello = buildJsonObject { put("groupsAcross", true) },
            network = NetworkView(joined = true, networks = listOf(joined)))
    }

    /** What a computer says of [name], another of the user's in its network. */
    private fun other(name: String) = NetworkComputer(name, online = true, own = true)

    private fun AppState.says(other: NetworkComputer): AppState {
        val view = requireNotNull(network)
        return copy(network = view.copy(networks = view.networks.map { it.copy(computers = it.computers.filter { row -> row.me } + other) }))
    }

    private fun change(name: String, to: (AppState) -> AppState) =
        compose.runOnIdle { computers = computers.map { if (it.computer.name == name) to(it) else it } }

    /** The [name] among the members: the Computer row over them holds each computer's too, out of sight, for its room. */
    private fun assertWrittenOut(name: String) {
        val layouts = mutableListOf<TextLayoutResult>()
        compose.onAllNodesWithText(name, useUnmergedTree = true).onLast().performSemanticsAction(SemanticsActions.GetTextLayoutResult) { read -> assertTrue(read(layouts)) }
        assertTrue("$name is cut", !layouts.single().hasVisualOverflow)
    }

    private fun row(said: String) = compose.onNodeWithContentDescription(said)
    private fun choice(name: String) = hasText(name) and hasClickAction() and isSelectable()
    private fun openMenu(computer: String) = compose.onNodeWithContentDescription("Computer: $computer").performScrollTo().performClick()
    private fun worksOn(computer: String) = compose.onNodeWithText("The group works only while $computer is on and awake.").assertExists()

    /** How many pixels each bot's row is under the name, however far the page is scrolled. */
    private fun places() = compose.onNode(hasSetTextAction()).getUnclippedBoundsInRoot().top.let { name ->
        rows.map { with(compose.density) { (compose.onNodeWithContentDescription(it, substring = true).getUnclippedBoundsInRoot().top - name).roundToPx() } }
    }
}
