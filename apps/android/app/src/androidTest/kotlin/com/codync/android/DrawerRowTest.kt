package com.codync.android

import android.graphics.Bitmap
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import com.codync.android.core.*
import com.codync.android.design.Palette
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** The rows of the bot list, each drawn on its own. */
class DrawerRowTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val reached = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct))

    @Test fun aBotSaysWhatItIsUntilItsFirstMessageAndTheLastWordsOfATurnThatFailed() {
        val bots = listOf(
            Bot("a", "Errand runner", backend = "claude", managedWorkspace = true),
            Bot("b", "Launch crew", kind = "group", members = listOf("a", "c")),
            Bot("c", "Release notes", status = "failed", lastMessage = "You: Write the notes", lastMine = true),
            Bot("d", "Docs writer", lastMessage = "The guide has its screenshots."))
        compose.setContent { Hosted { Column { for (bot in bots) BotRow(bot, reached) } } }
        for (said in listOf("Claude Code · Own folder", "2 bots", "You: Write the notes", "Docs writer")) compose.onNodeWithText(said).assertIsDisplayed()
        compose.onNodeWithText("The guide has its screenshots.").assertDoesNotExist()
    }

    @Test fun aPinnedWorkflowSaysWhereItRunsItsIdAndHowItsLastRunWent() {
        val workflow = WorkflowSummary("a1b2c3d4e5f6", "Nightly release", lastRun = WorkflowLastRun(status = "failed"), location = WorkflowLocation("nightly.ts", "site"))
        compose.setContent { Hosted { PinnedWorkflowRow(workflow, reached) } }
        for (said in listOf("Nightly release", "site · a1b2c3d4", "Failed")) compose.onNodeWithText(said).assertIsDisplayed()
    }

    @Test fun aPinnedWorkflowThatNeedsTheUserIsReadAsSuchOnce() {
        compose.setContent { Hosted { PinnedWorkflowRow(WorkflowSummary("nightly", "Nightly release", running = "approval"), reached) } }
        compose.onAllNodes(hasText("Needs you") or hasContentDescription("Needs you")).assertCountEquals(1)
    }

    @Test fun aPinnedWorkflowIsFaintWhileItsComputerCantBeReached() {
        val away = reached.copy(connection = LinkState.Failed("This phone cannot reach the computer."))
        compose.setContent {
            Hosted {
                Column(Modifier.background(Palette.background)) {
                    for (state in listOf(reached, away)) PinnedWorkflowRow(WorkflowSummary("nightly", "Nightly release"), state)
                }
            }
        }
        val (usual, faint) = contrast(0) to contrast(1)
        assertTrue("Its words must stand out less: $faint of 255, with the computer there $usual", faint < usual * 0.6)
    }

    /** How far the words of the [row]th workflow stand out from what is behind them. */
    private fun contrast(row: Int): Int {
        var words: Bitmap? = null
        compose.waitUntil(10_000) { words = compose.onAllNodesWithText("Nightly release")[row].pictureOrNull(); words != null }
        val picture = requireNotNull(words)
        val pixels = IntArray(picture.width * picture.height)
        picture.getPixels(pixels, 0, picture.width, 0, 0, picture.width, picture.height)
        return pixels.maxOf { Color.green(it) } - pixels.minOf { Color.green(it) }
    }
}
