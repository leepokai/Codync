package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.Text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

/** Two computers in the roster: a heading each that folds, the header's filter, and removing one keeps the other. Nothing links. */
class ComputerRosterTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val mac = Computer("roster-test-mac-000001", "Mac fixture", "mac")
    private val linux = Computer("roster-test-linux-0001", "Linux fixture", "linux")
    // A ready account: one still loading shows a spinner in the header, and the roster never settles.
    private val app = AccountContext(loading = false, setupComplete = true, account = AccountState(ready = true), computers = listOf(mac, linux))
    private fun state(computer: Computer, vararg bots: String) = AppState(computer, loading = false, rosterLoaded = true,
        connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct), bots = bots.map { Bot(it, it) })
    private fun heading(name: String) = hasContentDescription("$name,", substring = true) and isHeading()

    @Test fun browserDetailsStayBelowTheToolbarAfterSelectingASession() = compose.withPreviewAccounts(mac, linux) { accounts ->
        val hello = WireJson.parseToJsonElement(
            """{"browser":{"supported":true,"setup":{"state":"ready"},"open":[{"botId":"Shop","control":"bot","site":"shop.test"}]}}"""
        ).jsonObject
        val hosts = listOf(state(mac, "Shop").copy(hello = hello), state(linux))
        compose.setContent { Hosted { BrowserManager(hosts, accounts, 0.dp) {} } }
        compose.onNodeWithText("2 connected").assertIsDisplayed()
        compose.onNodeWithText("Shop").performClick()
        compose.onNodeWithContentDescription("Watch").assertIsDisplayed()
        val buttons = compose.onNodeWithContentDescription("Close the browser").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val title = compose.onNodeWithText("Shop").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val site = compose.onNodeWithText("shop.test", substring = true).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        assertTrue("The title must not reach under the buttons, nor either of them over the site",
            title.right <= buttons.left && maxOf(title.bottom, buttons.bottom) <= site.top)
    }

    @Test fun eachComputerHasAHeadingThatFoldsAndTheFilterShowsSomeOrOne() = compose.withPreviewAccounts(mac, linux) { accounts ->
        val context = compose.activity
        val hidden = RosterComputers.hidden(context)
        val folded = RosterComputers.folded(context)
        RosterComputers.setHidden(context, ""); RosterComputers.setFolded(context, emptySet())
        try {
            compose.setContent {
                Hosted {
                    var shown by remember { mutableStateOf("") }
                    BotListView(app, listOf(state(mac, "Mac bot"), state(linux, "Linux bot")), accounts, rememberDrawer(), null, {}, {}, NewChats(null, null), { _, _ -> },
                        shown, { shown = it }, mutableMapOf(), true, {}, emptyList(), {})
                }
            }
            compose.onNode(heading("Mac fixture")).assertIsDisplayed()
            compose.onNode(heading("Linux fixture")).assertIsDisplayed()
            compose.onNodeWithText("2 connected").assertIsDisplayed()
            // A tap on a heading folds its bots away, and unfolds them again.
            compose.onNode(heading("Linux fixture")).performClick()
            compose.onNodeWithText("Linux bot").assertDoesNotExist()
            compose.onNodeWithText("Mac bot").assertIsDisplayed()
            compose.onNode(heading("Linux fixture")).performClick()
            compose.onNodeWithText("Linux bot").assertIsDisplayed()
            // Leaving one out shows the other as the only computer: no headings.
            compose.computerAction("Linux fixture")
            compose.onNodeWithText("Linux bot").assertDoesNotExist()
            compose.onNode(heading("Mac fixture")).assertDoesNotExist()
            compose.onNodeWithText("1 connected").assertIsDisplayed()
            // The menu stays open for the next pick.
            compose.onNodeWithText("All computers").performClick()
            compose.onNodeWithText("Linux bot").assertIsDisplayed()
            compose.onNodeWithText("All computers").assertIsDisplayed()
        } finally {
            RosterComputers.setHidden(context, hidden); RosterComputers.setFolded(context, folded)
        }
    }

    /** One left out of the list isn't waited for: the mark that says it loads would stand there until it answers. */
    @Test fun aComputerLeftOutOfTheListDoesNotHoldBackTheFirstBot() = compose.withPreviewAccounts(mac, linux) { accounts ->
        val connecting = AppState(linux, loading = false)
        assertTrue(connecting.awaitsBots)
        compose.setContent { Hosted { BotListView(app, listOf(state(mac), connecting), accounts, rememberDrawer(), null, {}, {}, NewChats({}, null), { _, _ -> }, linux.id, {}, mutableMapOf(), true, {}, emptyList(), {}) } }
        compose.onNodeWithText("No bots yet").assertIsDisplayed()
        compose.onNodeWithText("Create your first bot").assertIsDisplayed()
    }

    @Test fun withGroupByComputerOffTheComputersBotsAreOneListAndABotMovesAmongAnothers() = compose.withPreviewAccounts(mac, linux) { accounts ->
        val context = compose.activity
        val hidden = RosterComputers.hidden(context)
        RosterComputers.setHidden(context, "")
        var saved by mutableStateOf(emptyList<String>())
        try {
            compose.setContent {
                Hosted {
                    BotListView(app, listOf(state(mac, "Mac one", "Mac two"), state(linux, "Linux one")), accounts, rememberDrawer(), null, {}, {}, NewChats(null, null),
                        { _, _ -> }, "", {}, mutableMapOf(), false, {}, saved) { saved = it }
                }
            }
            compose.onNode(heading("Mac fixture")).assertDoesNotExist()
            val top = { name: String -> compose.onNodeWithText(name).fetchSemanticsNode().boundsInRoot.top }
            assertTrue(top("Mac two") < top("Linux one"))
            // TalkBack's Move up takes the Linux bot past a Mac bot: the list keeps it there.
            val row = compose.onNodeWithContentDescription("Linux one on Linux fixture").fetchSemanticsNode()
            val moveUp = row.config[androidx.compose.ui.semantics.SemanticsActions.CustomActions].first { it.label == "Move up" }
            compose.runOnUiThread { moveUp.action() }
            compose.waitForIdle()
            assertEquals(listOf("${mac.id}/Mac one", "${linux.id}/Linux one", "${mac.id}/Mac two"), saved)
            assertTrue(top("Mac one") < top("Linux one") && top("Linux one") < top("Mac two"))
        } finally {
            RosterComputers.setHidden(context, hidden)
        }
    }

    @Test fun removingOneComputerKeepsTheOther() = compose.withPreviewAccounts(mac, linux) { accounts ->
        runBlocking(Dispatchers.Main) { accounts.close(mac.id) }
        assertNull(accounts.store(mac.id))
        assertNotNull(accounts.store(linux.id))
    }

    @Test fun theBotsTabSaysThatItsChatsComputerWasRemovedUntilAnotherChatIsChosen() = compose.withPreviewAccounts(mac, linux) { accounts ->
        compose.runOnUiThread { requireNotNull(accounts.store(linux.id)).openBot("Linux bot") }
        val states = mutableStateOf(listOf(state(mac, "Mac bot"), state(linux, "Linux bot")))
        compose.setContent {
            // The account's own state, as the app shows it: the tab's chats are kept there.
            val live by accounts.state.collectAsState()
            Hosted {
                MainTabs(live, states.value, accounts, {}, {}, {}, {}, { _, _ -> }, ExtensionsPlace(), {}, AppTab.Bots, {}) { chat, _ -> Text("The chat of ${chat.selectedBot}") }
            }
        }
        compose.onNodeWithText("The chat of Linux bot").assertIsDisplayed()
        runBlocking(Dispatchers.Main) { accounts.close(linux.id) }
        compose.runOnUiThread { states.value = states.value.take(1) }
        compose.onNodeWithText("This computer was removed").assertIsDisplayed()
        // Nobody asked for the other computer's bot, and the way to it is there.
        compose.onNodeWithText("The chat of Mac bot").assertDoesNotExist()
        compose.onNodeWithContentDescription("Bot list").assertIsDisplayed()
        compose.onNode(tab("Bots")).assertIsDisplayed()
        compose.runOnUiThread { requireNotNull(accounts.store(mac.id)).openBot("Mac bot") }
        compose.onNodeWithText("The chat of Mac bot").assertIsDisplayed()
        compose.onNodeWithText("This computer was removed").assertDoesNotExist()
    }

    @Test fun aSecondBackAtOnceLeavesTheTabItsOwnChat() = compose.withPreviewAccounts(mac, linux) { accounts ->
        compose.runOnUiThread {
            requireNotNull(accounts.store(mac.id)).openBot("Mac bot")
            requireNotNull(accounts.store(linux.id)).openBot("Linux bot", over = true)
            repeat(2) { accounts.closeChat() }
            assertEquals(listOf(ShownChat(mac.id, "Mac bot")), accounts.state.value.chats)
        }
    }

    @Test fun aRemovedComputerThatComesBackBringsItsChat() = compose.withPreviewAccounts(mac, linux) { accounts ->
        compose.runOnUiThread { requireNotNull(accounts.store(linux.id)).openBot("Linux bot") }
        runBlocking(Dispatchers.Main) {
            accounts.close(linux.id)
            assertEquals(emptyList<ShownChat>(), accounts.state.value.chats)
            accounts.open(linux)
        }
        assertEquals(listOf(ShownChat(linux.id, "Linux bot")), accounts.state.value.chats)
        assertNull(accounts.state.value.removedChat)
    }

    @Test fun theChatTellsOfAnotherComputersUpdateWithoutTheListAndOfItsOwnInTheBoxsPlace() = compose.withPreviewAccounts(mac, linux) { accounts ->
        compose.runOnUiThread { requireNotNull(accounts.store(mac.id)).openBot("Mac bot") }
        val refused = LinkState.Failed("Update Codync on that computer.", 426, VersionRefusal(null, null))
        val states = listOf(state(mac, "Mac bot"), state(linux, "Linux bot").copy(connection = refused, actualConnection = refused))
        compose.setContent {
            val live by accounts.state.collectAsState()
            Hosted {
                MainTabs(live, states, accounts, {}, {}, {}, {}, { _, _ -> }, ExtensionsPlace(), {}, AppTab.Bots, {}) { chat, tabs ->
                    Column { tabs.notices(); Text("The chat of ${chat.selectedBot}") }
                }
            }
        }
        compose.onNodeWithText("Update Codync on Linux fixture").assertIsDisplayed()
        compose.onNodeWithText("The chat of Mac bot").assertIsDisplayed()
        compose.runOnUiThread { requireNotNull(accounts.store(linux.id)).openBot("Linux bot") }
        compose.onNodeWithText("The chat of Linux bot").assertIsDisplayed()
        compose.onNodeWithText("Update Codync on Linux fixture").assertDoesNotExist()
    }
}
