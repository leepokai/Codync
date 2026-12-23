package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.LinkInteractionListener
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import java.io.File

class MarkdownLinkTest {
    private fun links(text: AnnotatedString) = text.getLinkAnnotations(0, text.length)
        .map { listOf(text.text.substring(it.start, it.end), (it.item as LinkAnnotation.Url).url) }

    @Test fun bareWebAddressesLinkAsEveryClientLinksThem() {
        val path = requireNotNull(System.getProperty("codync.bareLinks")) { "codync.bareLinks isn't set" }
        val cases = Json.parseToJsonElement(File(path).readText()).jsonObject.getValue("cases").jsonArray
        for (case in cases.map { it.jsonObject }) {
            val source = case.getValue("text").jsonPrimitive.content
            val expected = case.getValue("links").jsonArray.map { link -> link.jsonArray.map { it.jsonPrimitive.content } }
            assertEquals(source, expected, links(inline(source, Color.Gray, null)))
        }
    }

    @Test fun aBareAddressTapsAsBareAndAMarkdownLinkAsMarkdown() {
        val markdown = LinkInteractionListener {}
        val bare = LinkInteractionListener {}
        val text = inline("[docs](https://b.dev) or https://a.dev", Color.Gray, MarkdownLinks(markdown, bare))
        val listeners = text.getLinkAnnotations(0, text.length).map { (it.item as LinkAnnotation.Url).linkInteractionListener }
        assertEquals(2, listeners.size)
        assertSame(markdown, listeners[0])
        assertSame(bare, listeners[1])
    }

    @Test fun aBareAddressKeepsItsSentencePunctuationAsText() {
        assertEquals("see https://a.dev/x.", inline("see https://a.dev/x.", Color.Gray, null).text)
    }
}
