package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import org.junit.Assert.assertEquals
import org.junit.Test

class MarkdownLinkTest {
    private fun links(text: AnnotatedString) = text.getLinkAnnotations(0, text.length)
        .map { text.text.substring(it.start, it.end) to (it.item as LinkAnnotation.Url).url }

    private fun linksOf(source: String) = links(inline(source, Color.Gray, null))

    @Test fun onlyWebAndMailLinksStayLinks() {
        // #779: a path on the computer can't open on the phone, so its label is plain text.
        val text = inline("[web](HTTPS://codync.dev) [mail](mailto:a@b.c) [report](/Users/me/report.md) [rel](report.md)", Color.Gray, null)
        assertEquals(
            listOf("web" to "HTTPS://codync.dev", "mail" to "mailto:a@b.c"),
            links(text),
        )
    }

    @Test fun bareWebUrlsLinkLikeMarkdownLinks() {
        assertEquals(
            listOf("https://codync.dev/docs" to "https://codync.dev/docs"),
            linksOf("see https://codync.dev/docs end"),
        )
        assertEquals(
            listOf("http://localhost:3000/a?b=1&c=2#d" to "http://localhost:3000/a?b=1&c=2#d"),
            linksOf("http://localhost:3000/a?b=1&c=2#d"),
        )
        assertEquals(
            listOf("https://a.dev" to "https://a.dev", "https://b.dev/x" to "https://b.dev/x"),
            linksOf("https://a.dev and https://b.dev/x"),
        )
    }

    @Test fun aBareUrlLeavesItsTrailingPunctuationOut() {
        assertEquals(listOf("https://a.dev/x" to "https://a.dev/x"), linksOf("see https://a.dev/x."))
        assertEquals(listOf("https://a.dev/x" to "https://a.dev/x"), linksOf("(https://a.dev/x)"))
        assertEquals(listOf("https://a.dev/x" to "https://a.dev/x"), linksOf("https://a.dev/x)!"))
        assertEquals(
            listOf("https://en.wikipedia.org/wiki/A_(b)" to "https://en.wikipedia.org/wiki/A_(b)"),
            linksOf("https://en.wikipedia.org/wiki/A_(b)"),
        )
        assertEquals(
            listOf("https://en.wikipedia.org/wiki/A_(b)" to "https://en.wikipedia.org/wiki/A_(b)"),
            linksOf("https://en.wikipedia.org/wiki/A_(b))"),
        )
    }

    @Test fun noBareLinkInCodeInsideAWordOrAnotherScheme() {
        assertEquals(emptyList<Pair<String, String>>(), linksOf("`https://a.dev`"))
        assertEquals(emptyList<Pair<String, String>>(), linksOf("xhttps://a.dev"))
        assertEquals(emptyList<Pair<String, String>>(), linksOf("ftp://a.dev"))
        assertEquals(emptyList<Pair<String, String>>(), linksOf("javascript:alert(1)"))
        assertEquals(emptyList<Pair<String, String>>(), linksOf("file:///etc/passwd"))
    }

    @Test fun aMarkdownLinkNeverNestsABareUrl() {
        assertEquals(
            listOf("https://a.dev" to "https://b.dev"),
            linksOf("[https://a.dev](https://b.dev)"),
        )
        assertEquals(
            listOf("docs" to "https://b.dev", "https://a.dev" to "https://a.dev"),
            linksOf("[docs](https://b.dev) https://a.dev"),
        )
    }
}
