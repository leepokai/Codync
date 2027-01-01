package com.codync.android

import android.Manifest
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.LayoutDirection
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.MicSource
import com.codync.android.core.VoiceProvider
import com.codync.android.design.LocalTabShown
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** The message box while dictating: the bar in its row, and what each of its buttons leaves in the box. The microphone and the transcript are the test's. */
class DictationBarTest {
    @get:Rule val compose = createComposeRule()

    private class Mic : MicSource {
        var heard: ((ByteArray, Float) -> Unit)? = null
        override suspend fun start(frames: (ByteArray, Float) -> Unit, failed: () -> Unit) { heard = frames }
        override suspend fun stop() { heard = null }
    }

    private val mic = Mic()
    private val transcript = CompletableDeferred<String>()
    /** Whether the tab the box is in shows. */
    private var shown by mutableStateOf(true)
    private val service = DictationService(VoiceProvider.OpenAI, hasKey = { true }, openMic = { mic }, transcribe = { _, _ -> transcript.await() }, ended = {})

    @Before fun allowTheMicrophone() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.uiAutomation.grantRuntimePermission(instrumentation.targetContext.packageName, Manifest.permission.RECORD_AUDIO)
    }

    @Test fun anEmptyBoxIsOnlyTheBar() {
        open()
        val box = bounds("Dictate")
        record()
        val discard = bounds("Discard dictation"); val wave = bounds("Listening"); val stop = bounds("Stop dictating"); val send = bounds("Send")
        assertTrue("X, the wave, stop and send in a row", discard.right <= wave.left && wave.right <= stop.left && stop.right <= send.left)
        assertTrue("the wave has the row's width", wave.width > (send.right - discard.left) / 2)
        assertEquals("the row stays where it was", box.center.y, send.center.y, 1f)
        listOf("Dictate", "Dictation engine", "Call").forEach { compose.onNodeWithContentDescription(it).assertDoesNotExist() }
        compose.onNodeWithText("Ask Scout").assertIsNotDisplayed()
    }

    @Test fun discardingKeepsTheDraftAndDropsALateTranscript() {
        open()
        field().performTextInput("Check the parser")
        record()
        compose.onNodeWithContentDescription("Stop dictating").performClick()
        settle()
        compose.onNodeWithText("Transcribing…").assertIsDisplayed()
        field().performTextInput(" today")
        compose.onNodeWithContentDescription("Discard dictation").performClick()
        transcript.complete("and the tests")
        settle()
        compose.onNodeWithContentDescription("Dictate").assertIsDisplayed()
        field().assertTextEquals("Check the parser today")
    }

    @Test fun stoppingLeavesTheWordsToEdit() {
        open()
        field().performTextInput("Check the parser")
        record()
        compose.onNodeWithContentDescription("Stop dictating").performClick()
        transcript.complete("and the tests")
        settle()
        compose.onNodeWithContentDescription("Dictate").assertIsDisplayed()
        field().assertTextEquals("Check the parser and the tests")
    }

    @Test fun aTabThatHidesLetsGoOfTheMicrophoneAndKeepsWhatWasTyped() {
        open()
        field().performTextInput("Check the parser")
        record()
        compose.runOnIdle { shown = false }
        settle()
        assertNull("nothing listens behind another tab", mic.heard)
        compose.runOnIdle { shown = true }
        settle()
        compose.onNodeWithContentDescription("Dictate").assertIsDisplayed()
        field().assertTextEquals("Check the parser")
    }

    /** The box shrinks to the bar and grows back from its top: what a finger is on its way to never moves with it. */
    @Test fun theRowStaysWhileTheBoxChangesHeight() {
        open()
        val row = middle("Call")
        fun stays(change: String, button: String) = repeat(40) { frame ->
            compose.mainClock.advanceTimeByFrame()
            compose.onAllNodesWithContentDescription(button).fetchSemanticsNodes().firstOrNull()?.let {
                assertEquals("$change, frame $frame", row, it.positionInRoot.y + it.size.height / 2f, 1.5f)
            }
        }
        compose.onNodeWithContentDescription("Dictate").performClick()
        stays("the bar comes", "Send")
        mic.heard?.invoke(ByteArray(32_000), 0.6f)
        settle()
        compose.onNodeWithContentDescription("Stop dictating").performClick()
        settle()
        transcript.complete("Check the parser")
        stays("the words come", "Send")
        field().assertTextEquals("Check the parser")
    }

    @Test fun rightToLeftTheVoiceStillEndsBesideStop() {
        open(LayoutDirection.Rtl)
        record()
        val discard = bounds("Discard dictation"); val wave = bounds("Listening"); val stop = bounds("Stop dictating"); val send = bounds("Send")
        assertTrue(send.right <= stop.left && stop.right <= wave.left && wave.right <= discard.left)
    }

    private fun open(direction: LayoutDirection = LayoutDirection.Ltr) {
        compose.mainClock.autoAdvance = false
        val store = previewStore()
        val state = AppState(previewComputer, loading = false, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
        compose.setContent {
            Hosted {
                CompositionLocalProvider(LocalLayoutDirection provides direction, LocalTabShown provides shown) {
                    // Under a chat, whose end it stays at however tall it is.
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
                        MessageComposer(Bot("row", "Scout", status = "idle"), state, store, {}, dictationService = { service })
                    }
                }
            }
        }
        settle()
    }

    /** Taps the microphone and says a second of something. */
    private fun record() {
        compose.onNodeWithContentDescription("Dictate").performClick()
        settle()
        repeat(10) { mic.heard?.invoke(ByteArray(3_200), 0.6f); compose.mainClock.advanceTimeBy(100) }
    }

    private fun settle() { compose.mainClock.advanceTimeBy(1_000); compose.waitForIdle() }

    private fun field() = compose.onNode(hasSetTextAction())

    private fun middle(label: String): Float = bounds(label).center.y

    private fun bounds(label: String): Rect = compose.onNodeWithContentDescription(label).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
}
