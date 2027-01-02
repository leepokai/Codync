package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.test.platform.app.InstrumentationRegistry
import android.graphics.Bitmap
import java.io.File
import androidx.compose.ui.test.*
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.codync.android.core.*
import com.codync.android.design.TAB_ROW_HEIGHT
import com.codync.android.design.Text
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

/** Read-only roster fixture: nothing here pairs, saves or sends. */
class LayoutTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val computer = Computer("fixture-computer-00001", "Acceptance computer", "fixture")
    // Signed in: signed out, a build with accounts shows the welcome instead of the tabs.
    private val app = AccountContext(loading = false, setupComplete = true, computers = listOf(computer),
        account = AccountState(ready = true, configured = true, userId = "fixture-account",
            accounts = listOf(SavedAccount("fixture-account", "fixture-session", "alex@example.test", null))))
    private val state = AppState(computer, loading = false, rosterLoaded = true,
        connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct), bots = (1..5).map {
            Bot("bot-$it", "Bot $it", lastMessage = "A recent reply", unread = if (it == 1) 12 else 0)
        })
    /** Reached, and able to start a thread: the Threads tab waits for nothing. */
    private val starting = state.copy(hello = buildJsonObject { put("startThread", true) })
    /** It waits behind others, so there is nothing to load yet. */
    private val waits = WorkTask("t1", title = "Fix the login", status = WorkStatus.Waiting, createdAt = 1)
    private val busy = starting.copy(bots = listOf(Bot("bot-1", "Bot 1", work = listOf(waits))))
    private val computers = hasContentDescription("Computers,", substring = true)
    /** Bot 1's chat, longer than the screen. */
    private val long = run {
        val now = System.currentTimeMillis()
        val said = (1L..40L).map { Entry("said-$it", it, "bot-1", rev = it, kind = "agent", createdAt = now + it,
            data = buildJsonObject { put("text", "Answer $it"); put("author", "bot-1"); put("final", true) }) }
        state.copy(entries = said, historyEnd = mapOf("bot-1" to HistoryEnd.Complete))
    }

    @Test fun theBotListShowsFiveRowsAndKeepsActionsOnDemand() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(app, mapOf(computer.id to state), accounts) } }
        compose.openBotList()
        (1..5).forEach { compose.onNodeWithText("Bot $it").assertIsDisplayed() }
        // Unread shows as the row's dot.
        compose.onNodeWithTag("dot-unread").assertIsDisplayed()
        snapshot("roster")
        compose.onNodeWithText("New bot").assertDoesNotExist()
        compose.onNodeWithText("Account").assertDoesNotExist()
        compose.onNodeWithContentDescription("Account").performClick()
        compose.onNodeWithText("Account").assertIsDisplayed()
        compose.closeSheet()
        compose.onNodeWithText("Account").assertDoesNotExist()
        compose.onNodeWithContentDescription("New").performClick()
        compose.onNodeWithText("New group chat").assertIsDisplayed()
        compose.onNodeWithText("New bot").performClick()
        compose.onNodeWithContentDescription("Create").assertIsDisplayed()
        compose.onNode(hasSetTextAction() and hasText("Name your bot")).assertIsDisplayed()
        compose.closeSheet()
        compose.onNodeWithContentDescription("Create").assertDoesNotExist()
        compose.onNodeWithContentDescription("Account").performClick()
        compose.onNodeWithText("Settings").performClick()
        val gallery = compose.onNodeWithText("Show status").assertIsDisplayed()
        // The status gallery's widget previews never stop moving: step the clock by hand there.
        compose.mainClock.autoAdvance = false
        gallery.performClick()
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithText("Widget").assertIsSelected()
        compose.onNodeWithText("Choose your widget").performScrollTo()
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Choose your widget").assertIsDisplayed()
        snapshot("widget-gallery")
        compose.closeSheet()
        // The sheet slides away on a spring; until it's gone, its dim takes the next tap.
        repeat(50) { if (compose.onAllNodesWithText("Choose your widget").fetchSemanticsNodes().isNotEmpty()) compose.mainClock.advanceTimeBy(100) }
        compose.onNodeWithText("Choose your widget").assertDoesNotExist()
        compose.mainClock.autoAdvance = true
        compose.onNodeWithText("Show status").assertIsDisplayed()
        compose.onNodeWithContentDescription("Back").performClick()
        compose.closeSheet()
        compose.onNodeWithText("Account").assertDoesNotExist()
        compose.onNodeWithText("Bot 5").assertIsDisplayed()
        // The rest of the page beside the list brings it back.
        compose.onNodeWithTag("close-drawer").performClick()
        compose.onNodeWithText("Bot 5").assertDoesNotExist()
        compose.onNode(tab("Bots")).assertIsSelected()
    }

    @Test fun aTappedBotsChatTakesTheBotsTabFromWhereverTheListWasOpened() = compose.withPreviewAccounts(computer) { accounts ->
        compose.runOnUiThread { accounts.showChats(emptyList()) }
        compose.setContent {
            // Which chat shows, and that its tab comes to the front, is the account's.
            val live by accounts.state.collectAsState()
            Hosted { CodyncApp(app.copy(chats = live.chats, navigationRequest = live.navigationRequest, navigationPage = live.navigationPage), mapOf(computer.id to state), accounts) }
        }
        fun read() = compose.runOnIdle { requireNotNull(accounts.store(computer.id)).reading }
        // None was chosen yet: the list's first. Its own unread messages are in sight, so nothing has a dot.
        compose.onNode(chatTitle and hasText("Bot 1")).assertIsDisplayed()
        assertEquals(listOf("bot-1"), read())
        val unread = hasContentDescription("Unread")
        compose.onNode(tab("Bots") and unread).assertDoesNotExist()
        // The open list covers it: what comes then waits to be read.
        compose.openBotList()
        assertEquals(emptyList<String>(), read())
        compose.onNodeWithTag("close-drawer").performClick()
        compose.onNodeWithTag("close-drawer").assertDoesNotExist()
        assertEquals(listOf("bot-1"), read())
        compose.onNode(tab("More")).performClick()
        compose.onNode(tab("Bots") and unread).assertIsDisplayed()
        compose.openBotList()
        compose.onNodeWithText("Bot 3").performClick()
        compose.onNodeWithTag("close-drawer").assertDoesNotExist()
        compose.onNode(tab("Bots")).assertIsSelected()
        compose.onNode(chatTitle and hasText("Bot 3")).assertIsDisplayed()
        assertEquals(listOf("bot-3"), read())
        // Now the button to the list speaks for the first.
        compose.onNode(hasTestTag("open-drawer") and hasStateDescription("Unread")).assertIsDisplayed()
    }

    @Test fun aWideWindowHasTheListBesideThePage() = compose.withPreviewAccounts(computer) { accounts ->
        val wide = DpSize(900.dp, 1000.dp)
        val window = mutableStateOf(wide)
        val roster = mutableStateOf(starting)
        compose.runOnUiThread { accounts.showChats(emptyList()) }
        compose.setContent {
            // Which page shows is the account's.
            val live by accounts.state.collectAsState()
            DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(window.value)) {
                Hosted {
                    CodyncApp(app.copy(chats = live.chats, threads = live.threads, navigationRequest = live.navigationRequest, navigationPage = live.navigationPage),
                        mapOf(computer.id to roster.value), accounts)
                }
            }
        }
        val menu = compose.onNodeWithTag("open-drawer")
        val lastRow = compose.onNodeWithText("Bot 5")
        val threads = compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, "Thread list"))
        fun place(node: SemanticsNodeInteraction) = node.assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        menu.assertDoesNotExist()
        val list = place(lastRow)
        assertTrue("the page starts where the list ends", list.right <= place(compose.onNode(chatTitle and hasText("Bot 1"))).left)
        assertTrue("the tabs are the page's", list.right <= place(compose.onNode(tab("Bots"))).left)
        // A row changes the chat beside it, and the list stays.
        compose.onNodeWithText("Bot 3").performClick()
        compose.onNode(chatTitle and hasText("Bot 3")).assertIsDisplayed()
        lastRow.assertIsDisplayed()
        // The threads have their own list, the cards the bots'.
        compose.onNode(tab("Threads")).performClick()
        threads.assertIsDisplayed()
        lastRow.assertDoesNotExist()
        menu.assertDoesNotExist()
        compose.onNode(tab("More")).performClick()
        lastRow.assertIsDisplayed()
        threads.assertDoesNotExist()
        menu.assertDoesNotExist()
        // Made narrow, the window has the list under the page again.
        compose.runOnUiThread { window.value = DpSize(412.dp, 892.dp) }
        menu.assertIsDisplayed()
        lastRow.assertDoesNotExist()
        // Before there is a bot the page says how to make the first, or the list beside it, never both.
        val invitation = compose.onNodeWithText("No bots yet")
        compose.onNode(tab("Bots")).performClick()
        // Caught up (`rev`): until then the open chat's bot may yet come back, and the page waits for it.
        val current = buildJsonObject { put("startThread", true); put("rev", 0) }
        compose.runOnUiThread { roster.value = starting.copy(bots = emptyList(), hello = current) }
        invitation.assertIsDisplayed()
        compose.runOnUiThread { window.value = wide }
        invitation.assertIsDisplayed()
    }

    /** No drawer closes there and no tab changes over the list, which is all that closes its menus elsewhere. */
    @Test fun aLinkClosesWhatTheListBesideThePageHasOpen() = compose.withPreviewAccounts(computer) { accounts ->
        val context = mutableStateOf(app)
        compose.setContent { Wide { CodyncApp(context.value, mapOf(computer.id to starting), accounts) } }
        val ofTheBar = compose.onNodeWithText("New group chat")
        val ofARow = compose.onNodeWithText("Edit profile")
        fun openBars() = compose.onNodeWithContentDescription("New").performClick()
        openBars()
        ofTheBar.assertIsDisplayed()
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 1, navigationPage = LinkPage.Bots) }
        ofTheBar.assertDoesNotExist()
        compose.onNodeWithText("Bot 5").performTouchInput { longClick() }
        ofARow.assertIsDisplayed()
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 2, navigationPage = LinkPage.Bots) }
        ofARow.assertDoesNotExist()
        // What is opened after that stays.
        openBars()
        ofTheBar.assertIsDisplayed()
    }

    /** Nobody closes that list, which is when it takes up what came and moved elsewhere. */
    @Test fun theListBesideThePageCatchesUpByItself() = compose.withPreviewAccounts(computer) { accounts ->
        fun working(vararg titles: String) = starting.copy(bots = listOf(Bot("bot-1", "Bot 1", work = titles.mapIndexed { at, title ->
            WorkTask("task-$at", title = title, status = WorkStatus.Waiting, createdAt = at + 1L)
        })))
        val roster = mutableStateOf(working("Fix the login"))
        compose.setContent { Wide { CodyncApp(app, mapOf(computer.id to roster.value), accounts) } }
        compose.onNode(tab("Threads")).performClick()
        compose.onNodeWithText("Fix the login").assertIsDisplayed()
        val newer = compose.onAllNodesWithText("Write the notes")
        compose.runOnUiThread { roster.value = working("Fix the login", "Write the notes") }
        compose.waitForIdle()
        newer.assertCountEquals(0)
        // Once nobody has touched the app for 10 seconds.
        compose.waitUntil(60_000) { newer.fetchSemanticsNodes().isNotEmpty() }
        newer.onFirst().assertIsDisplayed()
    }

    @Test fun theListAndThePageBesideItSayNothingTwice() = compose.withPreviewAccounts(computer) { accounts ->
        val asked = app.copy(access = mapOf("studio" to AccessTicket("request", Long.MAX_VALUE, "123456", "studio", "key")))
        val outdated = starting.copy(bots = emptyList(), hello = buildJsonObject { put("version", "2.0.0") })
        compose.setContent { Wide { CodyncApp(asked, mapOf(computer.id to outdated), accounts) } }
        val inTheList = hasAnyAncestor(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, "Bot list"))
        // Each is found once: what has to be known first in the list, what waits for an answer on the page.
        compose.onNodeWithText("Update Codync on Acceptance computer").assertIsDisplayed().assert(inTheList)
        compose.onNodeWithText("Approve on Your computer").assertIsDisplayed().assert(!inTheList)
    }

    /** There a page's header has nothing at its start, only what stands at its end. */
    @Test fun aPagesTitleKeepsTheMiddleBesideTheList() {
        val second = Computer("fixture-computer-00002", "Second computer", "fixture")
        compose.withPreviewAccounts(computer, second) { accounts ->
            compose.runOnUiThread { accounts.show(ThreadReference(computer.id, "bot-1", ThreadReference.Name.Task(waits.id))) }
            compose.setContent {
                // What the tab shows is the account's.
                val live by accounts.state.collectAsState()
                Wide {
                    CodyncApp(app.copy(computers = listOf(computer, second), threads = live.threads),
                        mapOf(computer.id to busy, second.id to state.copy(computer = second, bots = emptyList())), accounts)
                }
            }
            fun place(node: SemanticsNodeInteraction) = node.assertIsDisplayed().fetchSemanticsNode().boundsInRoot
            // The second of the three tabs stands in the page's middle.
            val middle = place(compose.onNode(tab("Threads"))).center.x
            // A header's button, which would move the title by half its width.
            val slack = place(compose.onNodeWithContentDescription("New")).width / 4
            compose.onNode(tab("Threads")).performClick()
            assertEquals(middle, place(compose.onNodeWithTag("thread-title")).center.x, slack)
            compose.onNode(tab("More")).performClick()
            assertEquals(middle, place(compose.onNode(isHeading() and hasText("More"))).center.x, slack)
        }
    }

    /** In a window with room for the list beside the page. */
    @Composable private fun Wide(content: @Composable () -> Unit) =
        DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(DpSize(900.dp, 1000.dp))) { Hosted(content) }

    @Test fun aLinkPicksItsTabEvenWhenItArrivesWithTheTabs() = compose.withPreviewAccounts(computer) { accounts ->
        // A cold start: the link is counted while the account loads, before the tabs first show.
        val context = mutableStateOf(app.copy(loading = true))
        compose.setContent { Hosted { CodyncApp(context.value, mapOf(computer.id to starting), accounts) } }
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 1, navigationPage = LinkPage.Threads) }
        compose.onNode(tab("Threads")).assertIsSelected()
        // No thread was opened yet: the tab has a new one.
        compose.onNodeWithText("New thread with Bot 1").assertIsDisplayed()
        // Usage and the computers open as sheets over the tab in front, which stays as it was.
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 2, navigationPage = LinkPage.Usage) }
        compose.onNodeWithText("Usage").assertIsDisplayed()
        compose.onNodeWithContentDescription("Close").performClick()
        compose.onNodeWithText("Usage").assertDoesNotExist()
        compose.onNode(tab("Threads")).assertIsSelected()
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 3, navigationPage = LinkPage.Computers) }
        compose.onNodeWithText("Computer management").assertIsDisplayed()
        compose.onNode(tab("Threads")).assertIsSelected()
        // A computer's agents, connectors and skills are a page of the More tab, over its cards.
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 4, navigationPage = LinkPage.Marketplace) }
        compose.onNodeWithText("Computer management").assertDoesNotExist()
        compose.onNode(tab("More")).assertIsSelected()
        compose.onNodeWithText("Credentials").assertIsDisplayed()
        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithText("Credentials").assertDoesNotExist()
        compose.onNodeWithText("Workflows").assertIsDisplayed()
    }

    @Test fun aTapOnTheTabInFrontReturnsToItsStart() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(app, mapOf(computer.id to long), accounts) } }
        // The Bots tab's start is its chat's newest message.
        compose.onNodeWithText("Answer 40").assertIsDisplayed()
        compose.onNode(hasScrollToIndexAction()).performScrollToIndex(0)
        compose.onNodeWithText("Answer 40").assertDoesNotExist()
        compose.onNode(tab("Bots")).performClick()
        compose.onNodeWithText("Answer 40").assertIsDisplayed()
        // The More tab starts with its cards: a page open over them closes.
        compose.openMarketplace()
        compose.onNode(tab("More")).performClick()
        compose.onNodeWithText("Credentials").assertDoesNotExist()
        compose.onNodeWithText("Workflows").assertIsDisplayed()
    }

    @Test fun theMoreTabsSearchKeepsItsKeyboardAndBackClosesItBeforeTheTab() = compose.withPreviewAccounts(computer) { accounts ->
        val store = requireNotNull(accounts.store(computer.id))
        compose.setContent {
            // The workflow that is open is the store's.
            val live by store.state.collectAsState()
            val shown = state.copy(workflows = listOf(WorkflowSummary("weekly", "Weekly release")), workflow = live.workflow)
            Hosted { CodyncApp(app, mapOf(computer.id to shown), accounts) }
        }
        compose.onNode(tab("More")).performClick()
        compose.onNodeWithTag("card-extensions").assertIsDisplayed()
        val box = compose.onNode(hasSetTextAction())
        val result = compose.onNodeWithText("Weekly release")
        // The results wait for the registry under a spinner, which never stands still: step the clock by hand.
        compose.mainClock.autoAdvance = false
        box.performTextInput("r")
        compose.mainClock.advanceTimeBy(1_000)
        result.assertIsDisplayed()
        compose.onNodeWithTag("card-extensions").assertDoesNotExist()
        // The keyboard is the focused field's; the emulator's own may stay away.
        box.assertIsFocused()
        // Back goes from the workflow to the results that had it, then closes the search, and only then would leave the tab.
        result.performClick()
        compose.mainClock.advanceTimeBy(1_000)
        box.assertDoesNotExist()
        back()
        result.assertIsDisplayed()
        back()
        compose.onNodeWithContentDescription("Close search").assertDoesNotExist()
        compose.onNodeWithTag("card-extensions").assertIsDisplayed()
    }

    @Test fun aLinksPageHasTheCardsUnderItWhereASearchWasLeftOpen() = compose.withPreviewAccounts(computer) { accounts ->
        val context = mutableStateOf(app)
        compose.setContent { Hosted { CodyncApp(context.value, mapOf(computer.id to state), accounts) } }
        compose.onNode(tab("More")).performClick()
        compose.onNodeWithTag("card-extensions").assertIsDisplayed()
        // As above: the clock is stepped by hand, once the tab shows.
        compose.mainClock.autoAdvance = false
        compose.onNode(hasSetTextAction()).performTextInput("r")
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithTag("card-extensions").assertDoesNotExist()
        compose.runOnUiThread { context.value = app.copy(navigationRequest = 1, navigationPage = LinkPage.Marketplace) }
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithText("Credentials").assertIsDisplayed()
        back()
        compose.onNodeWithText("Credentials").assertDoesNotExist()
        compose.onNodeWithTag("card-extensions").assertIsDisplayed()
    }

    /** The system's Back, while the clock is stepped by hand. */
    private fun back() {
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.mainClock.advanceTimeBy(1_000)
    }

    @Test fun theTabsStayUnderTheirChatAndGiveWayToAPageOverItAndToTheKeyboard() = compose.withPreviewAccounts(computer) { accounts ->
        val own = listOf(ShownChat(computer.id, "bot-1"))
        val chats = mutableStateOf(own)
        compose.setContent {
            Hosted {
                MainTabs(app.copy(chats = chats.value), listOf(state), accounts, {}, {}, {}, {}, { _, _ -> }, MorePlace(), {}, AppTab.Bots, {}) { chat, _ ->
                    Text("The chat of ${chat.selectedBot}")
                }
            }
        }
        compose.onNodeWithText("The chat of bot-1").assertIsDisplayed()
        compose.onNode(tab("Bots")).assertIsDisplayed()
        compose.runOnUiThread { chats.value = own + ShownChat(computer.id, "bot-2") }
        compose.onNodeWithText("The chat of bot-2").assertIsDisplayed()
        compose.onNode(tab("Bots")).assertDoesNotExist()
        compose.runOnUiThread { chats.value = own }
        compose.onNodeWithText("The chat of bot-2").assertDoesNotExist()
        compose.onNode(tab("Bots")).assertIsDisplayed()
        keyboard(800)
        compose.onNode(tab("Bots")).assertDoesNotExist()
        keyboard(0)
        compose.onNode(tab("Bots")).assertIsDisplayed()
    }

    @Test fun theTabsGiveWayToTheBoxWhileAChatIsReadBackAndTheMessagesStayUnderTheFinger() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(app, mapOf(computer.id to long), accounts) } }
        val bots = compose.onNode(tab("Bots"))
        fun top(node: SemanticsNodeInteraction) = node.fetchSemanticsNode().boundsInRoot.top
        fun settle() = compose.mainClock.advanceTimeBy(1_000)
        val box = compose.onNode(hasSetTextAction())
        val resting = top(box)
        val row = with(compose.density) { TAB_ROW_HEIGHT.toPx() }
        /** The finger goes on by [steps] of 10 dp, up when less than nothing: down on the messages first ([lands]), at rest as it [leaves] them. */
        fun drag(steps: Int, lands: Boolean = false, leaves: Boolean = false) = compose.onNode(hasScrollToIndexAction()).performTouchInput {
            if (lands) down(center)
            val step = Offset(0f, (if (steps < 0) -10 else 10).dp.toPx())
            repeat(kotlin.math.abs(steps)) { moveBy(step) }
            if (leaves) {
                advanceEventTime(300)
                up()
            }
        }
        compose.mainClock.autoAdvance = false
        drag(30, lands = true)
        compose.mainClock.advanceTimeByFrame()
        val message = compose.onNodeWithText("Answer 25")
        val read = top(message)
        settle()
        bots.assertDoesNotExist()
        assertEquals("the box is in the tabs' place", resting + row, top(box), 1f)
        assertEquals("nothing moved under the finger", read, top(message), 1f)
        drag(-4)
        settle()
        bots.assertIsDisplayed()
        assertEquals(resting, top(box), 1f)
        // Read back again, and left there: the newest message brings the tabs along.
        drag(4, leaves = true)
        settle()
        bots.assertDoesNotExist()
        compose.onNodeWithContentDescription("Jump to latest").performClick()
        settle()
        compose.onNodeWithText("Answer 40").assertIsDisplayed()
        bots.assertIsDisplayed()
        // A keyboard has the box over it, and leaves the tabs there.
        drag(30, lands = true, leaves = true)
        settle()
        bots.assertDoesNotExist()
        keyboard(800)
        settle()
        keyboard(0)
        settle()
        bots.assertIsDisplayed()
    }

    @Test fun theThreadsTabKeepsItsThreadWhileANewOneIsLeftWithoutAWord() = compose.withPreviewAccounts(computer) { accounts ->
        compose.runOnUiThread { accounts.show(ThreadReference(computer.id, "bot-1", ThreadReference.Name.Task(waits.id))) }
        compose.setContent {
            // What the tab shows is the account's.
            val live by accounts.state.collectAsState()
            Hosted { CodyncApp(app.copy(threads = live.threads), mapOf(computer.id to busy), accounts) }
        }
        val thread = compose.onNodeWithTag("thread-title")
        compose.onNode(tab("Threads")).performClick()
        thread.assertIsDisplayed()
        // The tabs stay under a thread. A second tap opens a new one in its place.
        compose.onNode(tab("Threads")).performClick()
        compose.onNodeWithText("New thread with Bot 1").assertIsDisplayed()
        thread.assertDoesNotExist()
        compose.onNode(tab("Bots")).performClick()
        compose.onNode(tab("Threads")).performClick()
        thread.assertIsDisplayed()
    }

    @Test fun aNewThreadSaysWhoItIsWithInTheMiddleOnlyWhereThatHasRoomWhole() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(app, mapOf(computer.id to starting), accounts) } }
        compose.onNode(tab("Threads")).performClick()
        val intro = compose.onNodeWithText("New thread with Bot 1")
        // What TalkBack finds in the page's bar instead.
        val spoken = compose.onNodeWithContentDescription("New thread with Bot 1")
        intro.assertIsDisplayed()
        spoken.assertIsNotDisplayed()
        // All but the box as it is written in and the choices over it, as on a small phone.
        compose.onNodeWithContentDescription("What should it work on?").performSemanticsAction(SemanticsActions.RequestFocus)
        keyboard(compose.activity.window.decorView.height * 7 / 10)
        intro.assertIsNotDisplayed()
        spoken.assertIsDisplayed()
        compose.onNodeWithContentDescription("What should it work on?").assertIsDisplayed()
        keyboard(0)
        intro.assertIsDisplayed()
        spoken.assertIsNotDisplayed()
    }

    @Test fun aLongNewThreadStaysUnderTheButtonToTheList() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent { Hosted { CodyncApp(app, mapOf(computer.id to starting), accounts) } }
        compose.onNode(tab("Threads")).performClick()
        keyboard(compose.activity.window.decorView.height * 6 / 10)
        compose.onNodeWithContentDescription("What should it work on?").performTextInput((1..8).joinToString("\n") { "Line $it of what it should do" })
        // The choices over the box end at that button, and the box keeps its row of buttons.
        val list = compose.onNodeWithTag("open-drawer").getUnclippedBoundsInRoot()
        val who = compose.onNodeWithTag("thread-who").assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue("$who starts under $list", who.top >= list.bottom)
        compose.onNodeWithContentDescription("Send").assertIsDisplayed()
    }

    @Test fun aNewThreadsBoxIsEmptyOnceItsWordsWentWithTheThreadTheyStarted() = compose.withPreviewAccounts(computer) { accounts ->
        val store = requireNotNull(accounts.store(computer.id))
        val box = compose.onNodeWithContentDescription("What should it work on?")
        fun holds(words: String) = box.assert(SemanticsMatcher.expectValue(SemanticsProperties.EditableText, AnnotatedString(words)))
        fun type(words: String) {
            box.performTextInput(words)
            compose.runOnIdle { assertEquals(words, store.state.value.drafts[NEW_THREAD_DRAFT]?.text) }
        }
        fun leaveForTheThread() {
            compose.runOnUiThread { accounts.show(ThreadReference(computer.id, "bot-1", ThreadReference.Name.Task(waits.id))) }
            compose.waitForIdle()
            box.assertDoesNotExist()
        }
        // The tab in front, tapped again.
        fun startAnother() = compose.onNode(tab("Threads")).performClick()
        // The computer has them ([beginThread]).
        fun wordsWent() = compose.runOnUiThread { store.editDraft(NEW_THREAD_DRAFT, "") }
        compose.setContent {
            val live by accounts.state.collectAsState()
            val kept by store.state.collectAsState()
            Hosted { CodyncApp(app.copy(threads = live.threads), mapOf(computer.id to busy.copy(drafts = kept.drafts)), accounts) }
        }
        compose.onNode(tab("Threads")).performClick()
        leaveForTheThread()
        startAnother()
        type("Add a test")
        // Come back to while they are still on their way, sent from the page before.
        leaveForTheThread()
        startAnother()
        holds("Add a test")
        wordsWent()
        holds("")
        // They went while another thread was in the tab.
        type("And the docs")
        leaveForTheThread()
        wordsWent()
        startAnother()
        holds("")
    }

    @Test fun aCallGoesOnWithItsBarOnEveryPageAndItsBotLeadsBackToTheirChat() = compose.withPreviewAccounts(computer) { accounts ->
        val waits = WorkTask("t1", title = "Fix the login", status = WorkStatus.Waiting, createdAt = 1)
        val busy = starting.copy(bots = starting.bots.map { if (it.id == "bot-1") it.copy(work = listOf(waits)) else it })
        val shown = mutableStateOf(busy)
        val removed = mutableStateOf<ShownChat?>(null)
        compose.runOnUiThread { accounts.showChats(emptyList()) }
        compose.setContent {
            // Which page shows is the account's.
            val live by accounts.state.collectAsState()
            Hosted {
                CodyncApp(app.copy(chats = live.chats, threads = live.threads, navigationRequest = live.navigationRequest, navigationPage = live.navigationPage,
                    removedChat = removed.value), mapOf(computer.id to shown.value), accounts)
            }
        }
        val bar = compose.onNodeWithContentDescription("End call")
        val face = compose.onNodeWithTag("call-bot")
        val callButton = compose.onNodeWithContentDescription("Call")
        callButton.assertIsDisplayed()
        // The line of the bar never stands still: step the clock by hand.
        compose.mainClock.autoAdvance = false
        fun settle() = compose.mainClock.advanceTimeBy(1_000)
        fun turnTo(page: String) {
            compose.onNode(tab(page)).performClick()
            settle()
        }
        fun ring(voice: VoiceCallViewState?) {
            compose.runOnUiThread { shown.value = busy.copy(voice = voice) }
            settle()
        }
        ring(VoiceCallViewState("call-1", "bot-1", VoiceState(VoicePhase.Listening)))
        bar.assertIsDisplayed()
        // In its bot's own chat already.
        face.assertIsNotEnabled()
        callButton.assertDoesNotExist()
        turnTo("More")
        bar.assertIsDisplayed()
        val first = compose.onNodeWithText("Workflows").fetchSemanticsNode().boundsInRoot
        assertTrue("the cards start under the bar", bar.fetchSemanticsNode().boundsInRoot.bottom <= first.top)
        turnTo("Threads")
        compose.onNodeWithText("New thread with Bot 1").assertIsDisplayed()
        bar.assertIsDisplayed()
        compose.runOnUiThread { accounts.show(ThreadReference(computer.id, "bot-1", ThreadReference.Name.Task(waits.id))) }
        settle()
        compose.onNodeWithTag("thread-title").assertIsDisplayed()
        bar.assertIsDisplayed()
        // Another bot's chat, which offers a call of its own.
        compose.runOnUiThread { requireNotNull(accounts.store(computer.id)).openBot("bot-3") }
        settle()
        compose.onNode(chatTitle and hasText("Bot 3")).assertIsDisplayed()
        bar.assertIsDisplayed()
        callButton.assertIsDisplayed()
        // In place of a chat whose computer was removed meanwhile.
        fun remove(chat: ShownChat?) {
            compose.runOnUiThread { removed.value = chat }
            settle()
        }
        remove(ShownChat("removed-computer-0001", "bot-9"))
        compose.onNodeWithText("This computer was removed").assertIsDisplayed()
        bar.assertIsDisplayed()
        remove(null)
        turnTo("More")
        face.performClick()
        settle()
        compose.onNode(tab("Bots")).assertIsSelected()
        compose.onNode(chatTitle and hasText("Bot 1")).assertIsDisplayed()
        ring(null)
        bar.assertDoesNotExist()
        callButton.assertIsDisplayed()
    }

    @Test fun aConversationGoesBackToTheThreadItWasOpenedFrom() = compose.withPreviewAccounts(computer) { accounts ->
        val own = listOf(ShownChat(computer.id, "bot-1"))
        val conversation = own + ShownChat(computer.id, "bot-2")
        val chats = mutableStateOf(own)
        val front = mutableStateOf(AppTab.Threads)
        compose.setContent {
            Hosted {
                MainTabs(app.copy(chats = chats.value), listOf(starting), accounts, {}, {}, {}, {}, { _, _ -> }, MorePlace(), {}, front.value, { front.value = it }) { _, tabs ->
                    tabs.leading?.invoke()
                }
            }
        }
        fun show(next: List<ShownChat>, tab: AppTab) {
            compose.runOnUiThread { chats.value = next }
            // The tab follows what the account shows.
            compose.runOnIdle { front.value = tab }
        }
        for (from in listOf(AppTab.Threads, AppTab.Bots)) {
            show(own, from)
            show(conversation, AppTab.Bots)
            compose.onNodeWithContentDescription("Back").performClick()
            compose.runOnIdle { assertEquals(from, front.value) }
        }
    }

    @Test fun aSecondTapOnThreadsKeepsTheThreadWhereNoneCanStart() = compose.withPreviewAccounts(computer) { accounts ->
        val shown = mutableStateOf(starting.copy(hello = buildJsonObject { put("startThread", false) }))
        compose.setContent {
            Hosted {
                MainTabs(app, listOf(shown.value), accounts, {}, {}, {}, {}, { _, _ -> }, ExtensionsPlace(), {}, AppTab.Threads, {}) { _, _ -> }
            }
        }
        fun startsAfterATap(): Boolean {
            compose.onNode(tab("Threads")).performClick()
            return compose.runOnIdle { accounts.state.value.threads.starts }
        }
        assertFalse(startsAfterATap())
        compose.runOnUiThread { shown.value = starting }
        assertTrue(startsAfterATap())
    }

    /** Tells the app of a keyboard [height] px tall: the emulator's own may stay away. */
    private fun keyboard(height: Int) = compose.runOnUiThread {
        ViewCompat.dispatchApplyWindowInsets(compose.activity.findViewById(android.R.id.content),
            WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, height)).build())
    }

    @Test fun largerTextKeepsTheHeaderControlsAndUnreadDotAccessible() = compose.withPreviewAccounts(computer) { accounts ->
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 1.5f)) {
                Hosted { CodyncApp(app, mapOf(computer.id to state), accounts) }
            }
        }
        compose.openBotList()
        val account = compose.onNodeWithContentDescription("Account").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val summary = compose.onNode(computers).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val new = compose.onNodeWithContentDescription("New").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        compose.onNodeWithTag("dot-unread").assertIsDisplayed()
        assertTrue(account.right <= summary.left)
        assertTrue(summary.right <= new.left)
        snapshot("large-text")
        compose.onNode(computers).performClick()
        compose.onNodeWithText("Manage computers").assertIsDisplayed()
        compose.onNodeWithText("Connected").assertIsDisplayed()
    }

    private fun snapshot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("layoutSnapshots") != "true") return
        val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
        val file = File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "layout-$name.png")
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
