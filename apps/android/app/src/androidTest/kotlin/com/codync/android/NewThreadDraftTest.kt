package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.collectAsState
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

/** A new thread's box while it goes from a bot on one computer, Scout, to one on another, Pacer (iOS `NewThreadDraftTests`). */
class NewThreadDraftTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val other = Computer("fixture-computer-00002", "Other computer", "fixture-2")
    private val box get() = compose.onNodeWithContentDescription("What should it work on?")

    @Test fun aNewThreadsWordsGoAlongToAnotherComputerAndItsOwnWait() = withScoutAndPacer { scouts, pacers ->
        write(pacers, "Update the notes")
        box.performTextInput("Fix the tests")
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

    private fun write(on: AppStore, words: String) = compose.runOnUiThread { on.editDraft(NEW_THREAD_DRAFT, words) }

    private fun waits(on: AppStore, words: String?) = compose.runOnIdle { assertEquals(words, on.state.value.drafts[NEW_THREAD_DRAFT]?.text) }

    private fun holds(words: String) = box.assert(SemanticsMatcher.expectValue(SemanticsProperties.EditableText, AnnotatedString(words)))

    private fun pick(bot: String) {
        compose.onNodeWithTag("thread-who").performClick()
        compose.onNodeWithText(bot).performClick()
    }

    /** The page with Scout picked, as it opens with no last thread; the stores are its computer's and Pacer's. */
    private fun withScoutAndPacer(test: (AppStore, AppStore) -> Unit) = compose.withPreviewAccounts(previewComputer, other) { accounts ->
        val (scouts, pacers) = listOf(previewComputer, other).map { requireNotNull(accounts.store(it.id)) }
        compose.setContent {
            val states = listOf(scouts to "Scout", pacers to "Pacer").map { (store, bot) ->
                store.state.collectAsState().value.copy(actualConnection = LinkState.Ready(HostRoute.Direct), bots = listOf(Bot(bot, bot)))
            }
            Hosted { NewThreadPage(states.map { WorkingBot(it, it.bots.single()) }, plains = emptyList(), states, last = null, accounts, back = {}, opened = {}) }
        }
        test(scouts, pacers)
    }
}
