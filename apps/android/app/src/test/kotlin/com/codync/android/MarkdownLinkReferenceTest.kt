package com.codync.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.LinkAnnotation
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A link reference definition counts only with balanced parentheses in its destination (iOS `MarkdownLinkReferences`).
 * One that stays text still links its address as a bare one, without the bracket it didn't open.
 */
class MarkdownLinkReferenceTest {
    @Test fun unbalancedDestinationsStayText() {
        for ((source, expected, links) in listOf(
            Triple("[a]: https://x.dev/p()\n[a]", "a", listOf("https://x.dev/p()")),
            Triple("[a]: https://x.dev/p(\n[a]", "[a]: https://x.dev/p(\n[a]", listOf("https://x.dev/p")),
            Triple("[a]: https://x.dev/p)\n[a]", "[a]: https://x.dev/p)\n[a]", listOf("https://x.dev/p")),
            Triple("[a]: https://x.dev/p\\(\n[a]", "a", listOf("https://x.dev/p(")),
            Triple("[a]: <https://x.dev/p(>\n[a]", "a", listOf("https://x.dev/p(")),
            Triple("[a]: https://x.dev/p(\n[b]: https://x.dev/q\n[b]", "[a]: https://x.dev/p(\n[b]: https://x.dev/q\n[b]", listOf("https://x.dev/p", "https://x.dev/q")),
            Triple("[b]: https://x.dev/q\n[a]: https://x.dev/p(\n[b]", "[a]: https://x.dev/p(\nb", listOf("https://x.dev/p", "https://x.dev/q")),
        )) {
            val text = inline(source, Color.Gray, null)
            assertEquals(source, expected, text.text)
            assertEquals(source, links, text.getLinkAnnotations(0, text.length).map { (it.item as LinkAnnotation.Url).url })
        }
    }
}
