package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Test

/** The same cases as iOS `DictatedTextTests` and the desktop's `dictated-text.test.ts`. */
class DictatedTextTest {
    /** The box as the user leaves it after "Fix it" and the words "in the", how "in the parser" finds it, and what the bar's X leaves. */
    @Test fun `the user's own text stays`() {
        for ((typed, next, discarded) in listOf(
            Triple("Fix it in the", "Fix it in the parser", "Fix it"),
            // After the words, before them, and into the draft.
            Triple("Fix it in the today", "Fix it in the parser today", "Fix it today"),
            Triple("Please Fix it in the", "Please Fix it in the parser", "Please Fix it"),
            Triple("Fix this in the", "Fix this in the parser", "Fix this"),
            // Into the words: it goes after them, where the next ones don't write over it.
            Triple("Fix it in X the", "Fix it in the parserX ", "Fix it X "),
            // On both sides of them at once, also when the user's own text holds the same words.
            Triple("Please Fix it in the today", "Please Fix it in the parser today", "Please Fix it today"),
            Triple("Fix this in the today", "Fix this in the parser today", "Fix this today"),
            Triple("See in the log: Fix it in the today", "See in the log: Fix it in the parser today", "See in the log: Fix it today"),
            // Out of the draft, where what is left looks like the words' start.
            Triple("Fix in the", "Fix in the parser", "Fix"),
            // All of it gone, or replaced (a queued message brought back).
            Triple("", "in the parser", ""),
            Triple("Never mind", "Never mind in the parser", "Never mind"),
            Triple("What in the world", "What in the world in the parser", "What in the world"),
        )) {
            val first = DictatedText("Fix it").heard("in the", "Fix it")
            assertEquals("Fix it in the", first.box)
            assertEquals(discarded, first.discarded(typed))
            val second = first.heard("in the parser", typed)
            assertEquals(next, second.box)
            assertEquals(discarded, second.discarded(next))
        }
    }

    /** Before the first words, what is typed is the draft they go after; a blank draft goes as they come. */
    @Test fun `words go after the draft`() {
        for ((draft, typed, heard, discarded) in listOf(listOf("", "", "one", ""), listOf("", "Look", "Look one", "Look"), listOf("\n", "\n", "one", ""))) {
            val text = DictatedText(draft).heard("one", typed)
            assertEquals(heard, text.box)
            assertEquals(discarded, text.discarded(heard))
        }
    }

    @Test fun `an emoji changed for another stays whole`() {
        val text = DictatedText("Fix it").heard("in the", "Fix it").heard("in the", "Fix it in the 😀")
        assertEquals("Fix it 😁", text.discarded("Fix it in the 😁"))
    }
}
