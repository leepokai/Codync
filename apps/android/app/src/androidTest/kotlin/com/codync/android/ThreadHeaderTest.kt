package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.PlanDoc
import com.codync.android.core.PlanRing
import com.codync.android.core.TaskKind
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** A plan thread's page on a phone 375 dp wide, its reader's text at twice the size. */
class ThreadHeaderTest {
    @get:Rule val compose = createComposeRule()
    private val plan = WorkTask("task-plan", "Rework the sync engine", WorkStatus.Done, thread = "thread-plan", kind = TaskKind.Plan,
        planDoc = PlanDoc(1), plan = PlanRing("seven_day", "Weekly", 47, PlanRing.Level.Low))
    private val bot = Bot("header-fixture", "Scout", work = listOf(plan))

    @Test fun aPlansReadOnlyWordsKeepToOneLine() {
        open()
        val layouts = mutableListOf<TextLayoutResult>()
        compose.onNodeWithText("Planning · read only", useUnmergedTree = true)
            .performSemanticsAction(SemanticsActions.GetTextLayoutResult) { read -> assertTrue(read(layouts)) }
        assertEquals(1, layouts.single().lineCount)
    }

    /** Upright strokes fill the messages: blurred they are one even grey, and sharp they show light and dark beside the words. */
    @Test fun noMessageReadsThroughTheHeadersLastLine() {
        open()
        val page = compose.onNodeWithTag("page")
        val within = page.fetchSemanticsNode().boundsInRoot
        val words = compose.onNodeWithTag("thread-plan-read-only").fetchSemanticsNode().boundsInRoot
        val picture = page.captureToImage().toPixelMap()
        val dp = compose.density.density
        val beside = (words.right - within.left + 8 * dp).toInt()..(within.width - 40 * dp).toInt()
        assertTrue("the messages lie beside the words", beside.last - beside.first > 60 * dp)
        // The last line's letters: a line is 36 dp high, and stands on 10.
        val letters = (words.bottom - within.top - 28 * dp).toInt()..(words.bottom - within.top - 10 * dp).toInt()
        // Within a stroke's width of each other: the shadow of the glass above changes over more.
        val stroke = (10 * dp).toInt()
        val sharp = letters.maxOf { y -> beside.map { x -> picture[x, y].shade }.windowed(stroke) { it.max() - it.min() }.max() }
        assertTrue("messages show through by $sharp", sharp < 0.05f)
    }

    private val Color.shade get() = (red + green + blue) / 3

    private fun open() {
        val messages = (1L..12L).map {
            Entry("message-$it", it, "thread-plan", rev = it, kind = "user", data = JsonObject(mapOf("text" to JsonPrimitive("l".repeat(400)))))
        }
        val state = AppState(previewComputer, loading = false, bots = listOf(bot), threadEntries = mapOf("thread-plan" to messages))
        val store = previewStore()
        compose.setContent {
            Hosted {
                CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) {
                    Box(Modifier.requiredWidth(375.dp).fillMaxHeight().testTag("page")) {
                        ThreadChat(bot, plan.id, state, store, ChatOnTabs({ GlassBackButton {} }), openDetails = null, openArtifact = {}, openThread = {}, back = {})
                    }
                }
            }
        }
        compose.waitForIdle()
    }
}
