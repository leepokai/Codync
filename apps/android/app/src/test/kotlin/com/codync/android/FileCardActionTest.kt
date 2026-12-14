package com.codync.android

import com.codync.android.core.SharedFile
import org.junit.Assert.assertEquals
import org.junit.Test

/** What a double tap on a shared file's card runs. */
class FileCardActionTest {
    private fun file(name: String, preview: String? = null, plays: Boolean = false) =
        SharedFile("f1", name, 100, "0".repeat(64), plays, preview)

    @Test fun aPreviewableFilePreviewsAndOthersKeepTheirActions() {
        assertEquals(CardAction.Preview, cardAction(file("作業.pdf", "pdf")))
        assertEquals(CardAction.Preview, cardAction(file("page.html", "text")))
        assertEquals(CardAction.View, cardAction(file("a.png")))
        assertEquals(CardAction.Play, cardAction(file("note.m4a", plays = true)))
        assertEquals(CardAction.Download, cardAction(file("deck.pptx")))
        assertEquals(CardAction.Download, cardAction(file("big.pdf")))
    }
}
