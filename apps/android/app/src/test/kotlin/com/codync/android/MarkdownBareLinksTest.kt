package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.LinkAnnotation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownBareLinksTest {
    @Test fun aBareAddressIsALinkWithoutThePunctuationThatEndedIt() {
        val text = inline("preview at http://localhost:18186, then https://example.com/x?y=1.", Color.Gray, null)
        assertEquals("preview at http://localhost:18186, then https://example.com/x?y=1.", text.text)
        val links = text.getLinkAnnotations(0, text.length)
            .map { text.text.substring(it.start, it.end) to (it.item as LinkAnnotation.Url).url }
        assertEquals(
            listOf(
                "http://localhost:18186" to "http://localhost:18186",
                "https://example.com/x?y=1" to "https://example.com/x?y=1",
            ),
            links,
        )
    }

    @Test fun aBareAddressInCodeStaysText() {
        val text = inline("run `curl http://localhost:3000`", Color.Gray, null)
        assertTrue(text.getLinkAnnotations(0, text.length).isEmpty())
    }

    @Test fun aLinkLabelKeepsOnlyItsOwnLink() {
        val text = inline("[see http://a.dev](https://b.dev)", Color.Gray, null)
        val links = text.getLinkAnnotations(0, text.length)
        assertEquals(1, links.size)
        assertEquals("https://b.dev", (links[0].item as LinkAnnotation.Url).url)
    }

    @Test fun trimsOnlyThePunctuationThatEndedTheAddress() {
        assertEquals("https://x.dev", trimBareUrl("https://x.dev."))
        assertEquals("http://x.dev/a(b)", trimBareUrl("http://x.dev/a(b)"))
        assertEquals("http://x.dev/a(b)", trimBareUrl("http://x.dev/a(b))"))
        assertEquals("https://x.dev", trimBareUrl("https://x.dev**"))
    }
}
