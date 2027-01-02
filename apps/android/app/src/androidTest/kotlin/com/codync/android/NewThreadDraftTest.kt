package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.text.AnnotatedString
import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/**
 * A new thread's page over two computers, one with the bot Scout and the other with Pacer: what its box holds as it goes from one to
 * the other (iOS `NewThreadDraftTests`), and when its choices can change.
 */
class NewThreadDraftTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val other = Computer("fixture-computer-00002", "Other computer", "fixture-2")
    /** The computers a thread can start on without a bot, by id. */
    private var plains by mutableStateOf(emptySet<String>())
    /** What its computers have under way (`AppState.busy`). */
    private var busy by mutableStateOf(emptySet<String>())
    @Volatile private var keyboardIsUp = false
    private val box get() = compose.onNodeWithContentDescription("What should it work on?")

    @Test fun aNewThreadsWordsGoAlongToAnotherComputerAndItsOwnWait() = withScoutAndPacer { scouts, pacers ->
        write(pacers, "Update the notes")
        write(scouts, "Fix the tests")
        pick("Pacer")
        holds("Fix the tests")
        waits(scouts, "Update the notes")
        pick("Scout")
        holds("Fix the tests")
        waits(pacers, "Update the notes")
    }

    @Test fun withNothingWrittenTheBoxShowsWhatWaitsOnTheOtherComputer() = withScoutAndPacer { scouts, pacers ->
        write(pacers, "Update the notes")
        holds("")
        pick("Pacer")
        holds("Update the notes")
        waits(scouts, null)
    }

    @Test fun itsChoicesAreOffWhileTheThreadIsOnItsWay() = withScoutAndPacer { _, _ ->
        openBox()
        val choices = listOf(hasTestTag("thread-who"), hasTestTag("thread-folder"), hasContentDescription("Model")).map { compose.onNode(it) }
        choices.forEach { it.assertIsEnabled() }
        compose.runOnUiThread { busy = setOf(startThreadKey("Scout")) }
        choices.forEach { it.assertIsNotEnabled() }
        compose.runOnUiThread { busy = emptySet() }
        choices.forEach { it.assertIsEnabled() }
    }

    /** It has no messages to read while one is typed, so the keyboard goes as on any other page (iOS `KeyboardAwayTests`). */
    @Test fun aDragDownPutsItsKeyboardAway() = withScoutAndPacer { _, _ ->
        box.performClick().assertIsFocused()
        compose.waitUntil(5_000) { keyboardIsUp }
        compose.onRoot().performTouchInput { swipeDown(startY = height * 0.15f, endY = height * 0.35f) }
        box.assertIsNotFocused()
        compose.waitUntil(5_000) { !keyboardIsUp }
    }

    @Test fun withoutABotItCanLeaveAComputerThatWentAway() {
        plains = setOf(previewComputer.id, other.id)
        withScoutAndPacer { mine, others ->
            pick("Other computer", from = "thread-folder")
            write(others, "Fix the tests")
            compose.runOnUiThread { plains = setOf(previewComputer.id) }
            pick("Fixture computer", from = "thread-folder")
            holds("Fix the tests")
            waits(mine, "Fix the tests")
        }
    }

    /** Not typed in the box: that brings the keyboard, and a tap on a choice can miss it while the keyboard still lifts it. */
    private fun write(on: AppStore, words: String) = compose.runOnUiThread { on.editDraft(NEW_THREAD_DRAFT, words) }

    private fun waits(on: AppStore, words: String?) = compose.runOnIdle { assertEquals(words, on.state.value.drafts[NEW_THREAD_DRAFT]?.text) }

    private fun holds(words: String) = box.assert(SemanticsMatcher.expectValue(SemanticsProperties.EditableText, AnnotatedString(words)))

    /** The choices over the box come as it is written in, or hold words. */
    private fun openBox() {
        box.performClick()
        compose.waitUntil(5_000) { keyboardIsUp }
        compose.waitForIdle()
    }

    private fun pick(row: String, from: String = "thread-who") {
        if (compose.onAllNodesWithTag(from).fetchSemanticsNodes().isEmpty()) openBox()
        compose.onNodeWithTag(from).performClick()
        compose.onNodeWithText(row).performClick()
    }

    /**
     * The page as it opens with no last thread: with Scout, or without a bot on the first of [plains]. The stores are Scout's computer's
     * and Pacer's.
     */
    private fun withScoutAndPacer(test: (AppStore, AppStore) -> Unit) = compose.withPreviewAccounts(previewComputer, other) { accounts ->
        val (scouts, pacers) = listOf(previewComputer, other).map { requireNotNull(accounts.store(it.id)) }
        // As from another tab: what the test before this one picked is gone.
        compose.runOnUiThread { accounts.leaveThreads(); accounts.startThread() }
        compose.setContent {
            val app by accounts.state.collectAsState()
            val states = listOf(scouts to "Scout", pacers to "Pacer").map { (store, bot) ->
                store.state.collectAsState().value.copy(actualConnection = LinkState.Ready(HostRoute.Direct), bots = listOf(Bot(bot, bot)), busy = busy)
            }
            val starts = ThreadStarts(states.map { WorkingBot(it, it.bots.single()) }, states.filter { it.computer.id in plains })
            Hosted {
                HearsKeyboard { keyboardIsUp = it }
                NewThreadPage(app.copy(lastNewThread = null), starts, states, accounts, ChatOnTabs({}), typing = false, typed = {})
            }
        }
        test(scouts, pacers)
    }
}
