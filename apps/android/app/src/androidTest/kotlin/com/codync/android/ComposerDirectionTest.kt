package com.codync.android

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import com.codync.android.core.Bot
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** Which edge of the message box a text starts at (#819). */
class ComposerDirectionTest {
    @get:Rule val compose = createComposeRule()

    @Test fun arabicStartsAtTheBoxesRightEdgeAndEnglishAtItsLeft() {
        val online = LinkState.Ready(HostRoute.Direct)
        val state = AppState(previewComputer, loading = false, connection = online, actualConnection = online)
        val store = previewStore()
        compose.setContent { Hosted { MessageComposer(Bot("direction", "Scout"), state, store, null, null) } }
        val field = compose.onNode(hasSetTextAction())

        field.performTextInput("مرحبا")
        assertEquals("Arabic's right edge", field.fetchSemanticsNode().size.width.toFloat(), layout(field).getLineRight(0), 2f)
        field.performTextReplacement("Hello")
        assertEquals("English's left edge", 0f, layout(field).getLineLeft(0), 2f)
    }

    private fun layout(field: SemanticsNodeInteraction): TextLayoutResult {
        val results = mutableListOf<TextLayoutResult>()
        field.performSemanticsAction(SemanticsActions.GetTextLayoutResult) { read -> assertTrue(read(results)) }
        return results.single()
    }
}
