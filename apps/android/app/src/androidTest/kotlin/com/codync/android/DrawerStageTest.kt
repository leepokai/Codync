package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.codync.android.design.Text
import com.codync.android.design.scrollsAcross
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** The page over the drawer's lists, moved by a finger: which swipes are the page's, and what closes the list. */
class DrawerStageTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val list get() = compose.onNodeWithText("Scout")
    private val threads get() = compose.onNodeWithText("Fix the login")
    private val table get() = compose.onNodeWithTag("table")
    private val messages get() = compose.onNodeWithTag("messages")
    private val words get() = compose.onNodeWithTag("words")
    /** What is left of the page beside the list. */
    private val strip get() = compose.onNodeWithTag("close-drawer")
    private val scrolledAlong get() = table.fetchSemanticsNode().config[SemanticsProperties.HorizontalScrollAxisRange].value()

    @Before fun aPageWithATableOverItsMessages() = compose.setContent { Hosted {
        val drawer = rememberDrawer()
        DrawerStage(drawer, swipes = true, bots = { Text("Scout") }, threads = { Text("Fix the login") }) {
            Column(Modifier.fillMaxSize()) {
                for (list in DrawerList.entries) DrawerButton(list.title, null) { drawer.turnTo(list); drawer.open() }
                Box(Modifier.testTag("table").fillMaxWidth().scrollsAcross()) { Box(Modifier.size(2_000.dp, 120.dp)) }
                PlainInput("scout@example.com", {}, "Username or email", Modifier.testTag("words"))
                LazyColumn(Modifier.testTag("messages").fillMaxWidth().weight(1f)) { items(60) { Text("Message $it", Modifier.height(48.dp)) } }
            }
        }
    } }

    /** Clear of the screen's edges, which are the system's. */
    private fun SemanticsNodeInteraction.swipeAcross(from: Float, to: Float, slant: Float = 0f, durationMillis: Long = 200) =
        performTouchInput { swipe(percentOffset(from, .5f), percentOffset(to, .5f + slant), durationMillis) }

    @Test fun aSwipeToTheRightOpensTheListAndWhatIsLeftOfThePageClosesIt() {
        list.assertDoesNotExist()
        messages.swipeAcross(.6f, .3f)
        list.assertDoesNotExist()
        messages.swipeAcross(.3f, .7f)
        list.assertIsDisplayed()
        // Beside the open list the page is one button.
        messages.assertDoesNotExist()
        strip.performClick()
        list.assertDoesNotExist()
        messages.assertIsDisplayed()
    }

    @Test fun anOpenListIsPushedBackByASwipe() {
        compose.onNodeWithContentDescription("Bot list").performClick()
        list.assertIsDisplayed()
        compose.onRoot().swipeAcross(.85f, .3f)
        list.assertDoesNotExist()
    }

    @Test fun aTableScrolledAlongKeepsItsSwipeUntilItIsBackAtItsStart() {
        // Slowly, so it isn't thrown further than the swipe back brings it.
        table.swipeAcross(.6f, .4f, durationMillis = 800)
        assertTrue(scrolledAlong > 0f)
        table.swipeAcross(.2f, .8f)
        assertEquals(0f, scrolledAlong)
        list.assertDoesNotExist()
        table.swipeAcross(.2f, .8f)
        list.assertIsDisplayed()
    }

    @Test fun aSwipeIsForTheWordsOnlyWhileTheyAreEdited() {
        words.swipeAcross(.2f, .8f)
        list.assertIsDisplayed()
        strip.performClick()
        words.performClick()
        words.assertIsFocused()
        words.swipeAcross(.2f, .8f)
        list.assertDoesNotExist()
    }

    @Test fun aScrollStaysTheListsAlsoWhenItSlants() {
        messages.swipeAcross(.4f, .6f, slant = -.4f)
        list.assertDoesNotExist()
        compose.onNodeWithText("Message 0").assertDoesNotExist()
    }

    @Test fun talkBackHearsEachListComeAndGoAndBackClosesIt() {
        for ((title, shown, other) in listOf(Triple("Bot list", list, threads), Triple("Thread list", threads, list), Triple("Bot list", list, threads))) {
            val pane = SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, title)
            compose.onNode(pane).assertDoesNotExist()
            compose.onNodeWithContentDescription(title).performClick()
            compose.onNode(pane).assertIsDisplayed()
            shown.assertIsDisplayed()
            other.assertDoesNotExist()
            compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
            compose.onNode(pane).assertDoesNotExist()
            shown.assertDoesNotExist()
        }
    }
}
