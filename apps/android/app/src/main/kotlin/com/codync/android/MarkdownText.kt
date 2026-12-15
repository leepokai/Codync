package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.LinkInteractionListener
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import coil3.ImageLoader
import com.codync.android.core.MarkdownBlocks
import com.codync.android.core.MarkdownBlocks.Block
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.HardLineBreak
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.Link
import org.commonmark.node.Node
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.parser.IncludeSourceSpans
import org.commonmark.parser.Parser

val LocalNetworkImages = staticCompositionLocalOf<ImageLoader> { error("Missing image loader") }

/**
 * The reply renderer of iOS `MarkdownText`: `MarkdownBlocks` for the blocks, inline styling for
 * bold, italic, code, strikethrough and links. Images show as their text: a reply never makes
 * the phone fetch an address.
 */
@Composable fun MarkdownText(source: String, selectable: Boolean = true, color: Color = Palette.text) {
    val blocks = remember(source) { MarkdownBlocks.parse(source) }
    val content: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { for (block in blocks) MarkdownBlock(block, color) }
    }
    if (selectable) SelectionContainer(content = content) else content()
}

@Composable private fun MarkdownBlock(block: Block, ink: Color) {
    val code = Palette.text.copy(alpha = 0.08f)
    val links = markdownLinks()
    when (block) {
        is Block.Paragraph -> Text(inline(block.text, code, links), style = Type.body, color = ink)
        is Block.Heading -> Text(inline(block.text, code, links), style = when (block.level) {
            1 -> Type.title3.bold; 2 -> Type.headline; else -> Type.subheadline.bold
        }, color = ink)
        is Block.Bullet -> Row(Modifier.padding(start = 16.dp * block.depth), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(block.marker, style = Type.body.monospacedDigit, color = Palette.secondary)
            Text(inline(block.text, code, links), style = Type.body, color = ink)
        }
        Block.Rule -> Box(Modifier.padding(vertical = 4.dp).fillMaxWidth().height(1.dp).background(Palette.border))
        is Block.Table -> MarkdownTable(block, code, ink)
        is Block.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(Palette.border))
            Text(inline(block.text, code, links), Modifier.padding(start = 10.dp), style = Type.body, color = Palette.secondary)
        }
        is Block.Code -> Box(Modifier.fillMaxWidth().clip(RoundedRectangle(8.dp)).background(Palette.codeBackground)
            .horizontalScroll(rememberScrollState())) {
            Text(block.text, Modifier.padding(10.dp), style = Type.footnote.monospaced, color = Palette.text, softWrap = false)
        }
    }
}

/** A table: a bold header and hairlines between rows, scrolling sideways when wide. */
@Composable private fun MarkdownTable(table: Block.Table, code: Color, ink: Color) {
    val links = markdownLinks()
    val columns = maxOf(table.header.size, table.rows.maxOfOrNull { it.size } ?: 0)
    val rows = listOf(table.header) + table.rows
    Box(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            for (column in 0 until columns) Column(Modifier.width(IntrinsicSize.Max), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                for ((index, row) in rows.withIndex()) {
                    if (index > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(Palette.border))
                    Text(inline(row.getOrElse(column) { "" }, code, links), Modifier.heightIn(min = 22.dp),
                        style = if (index == 0) Type.body.semibold else Type.body, color = ink, softWrap = false)
                }
            }
        }
    }
}

private val inlineParser = Parser.builder().extensions(listOf(StrikethroughExtension.create()))
    .includeSourceSpans(IncludeSourceSpans.BLOCKS_AND_INLINES).build()

/**
 * Opens a reply's link and records `link_opened` as `markdown` (iOS `trackedLinks(.markdown)`). With
 * no app for the link (no browser or mail app) the tap does nothing instead of crashing.
 */
@Composable private fun markdownLinks(): LinkInteractionListener {
    val uriHandler = LocalUriHandler.current
    return remember(uriHandler) {
        LinkInteractionListener { runCatching { uriHandler.open((it as LinkAnnotation.Url).url, OutboundLink.Markdown) } }
    }
}

/** Whether a link opens anywhere (web or mail): a path on the computer can't open on the phone (#779). URL schemes ignore case. */
private fun isWebLink(destination: String) =
    listOf("http://", "https://", "mailto:").any { destination.startsWith(it, ignoreCase = true) }

/** A bare web address in a reply (#1012): `http://localhost:18186`, `https://example.com/x?y=1`. */
private val bareUrl = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)

/** Where a bare address ends: before punctuation that ends its sentence or wraps it, and a closing bracket only when
 * more opened than closed inside it. A trailing Markdown marker (`*`, `_`, `~`) is not part of the address. */
internal fun trimBareUrl(raw: String): String {
    fun count(text: String, ch: Char) = text.count { it == ch }
    var end = raw.length
    while (end > 0) {
        val ch = raw[end - 1]
        val inside = raw.substring(0, end)
        val trim = when (ch) {
            '.', ',', ';', ':', '!', '?', '\'', '"', '*', '_', '~' -> true
            ')' -> count(inside, '(') < count(inside, ')')
            ']' -> count(inside, '[') < count(inside, ']')
            '}' -> count(inside, '{') < count(inside, '}')
            else -> false
        }
        if (!trim) break
        end--
    }
    return raw.substring(0, end)
}

/** Appends `text`, its bare web addresses marked as links too (#1012). An address that is only its scheme
 * (`https://`) stays text. */
private fun AnnotatedString.Builder.appendWithLinks(text: String, onLink: LinkInteractionListener?) {
    var last = 0
    for (match in bareUrl.findAll(text)) {
        val url = trimBareUrl(match.value)
        val scheme = url.indexOf("://") + 3
        if (url.length <= scheme) continue
        if (match.range.first > last) append(text.substring(last, match.range.first))
        pushLink(LinkAnnotation.Url(url, TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline)), onLink))
        append(url)
        pop()
        last = match.range.first + url.length
    }
    if (last < text.length) append(text.substring(last))
}

/**
 * Inline Markdown: links underlined (the theme is monochrome), inline code on a soft tint. Only web
 * and mail links stay links: a path on the computer can't open on the phone (#779).
 */
internal fun inline(source: String, codeTint: Color, onLink: LinkInteractionListener?): AnnotatedString {
    // Inline only: indentation would otherwise read as a code block.
    val inlineSource = source.lines().joinToString("\n") { it.trimStart() }
    val document = inlineParser.parse(inlineSource)
    if ("**" in inlineSource) MarkdownStrong.recover(document, inlineSource)
    return buildAnnotatedString {
        // A bare address inside a link's label has no link of its own (`appendWithLinks`).
        var links = 0
        fun visit(node: Node) {
            val style = when (node) {
                is StrongEmphasis -> SpanStyle(fontWeight = FontWeight.SemiBold)
                is Emphasis -> SpanStyle(fontStyle = FontStyle.Italic)
                is Code -> SpanStyle(fontFamily = FontFamily.Monospace, background = codeTint)
                is Strikethrough -> SpanStyle(textDecoration = TextDecoration.LineThrough)
                else -> null
            }
            if (style != null) pushStyle(style)
            val link = (node as? Link)?.destination?.takeIf(::isWebLink)
            if (link != null) {
                pushLink(LinkAnnotation.Url(link, TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline)), onLink))
                links++
            }
            when (node) {
                is org.commonmark.node.Text -> if (links > 0) append(node.literal) else appendWithLinks(node.literal, onLink)
                is Code -> append(node.literal)
                is SoftLineBreak, is HardLineBreak -> append("\n")
                is HtmlInline -> append(node.literal)
                is org.commonmark.node.HtmlBlock -> append(node.literal.trimEnd())
                is org.commonmark.node.FencedCodeBlock -> append(node.literal.trimEnd())
                is Image -> children(node).forEach(::visit)
                else -> children(node).forEach(::visit)
            }
            if (link != null) {
                pop()
                links--
            }
            if (style != null) pop()
        }
        // Paragraphs of a multi-line block keep their line breaks.
        children(document).forEachIndexed { index, paragraph -> if (index > 0) append("\n\n"); visit(paragraph) }
    }
}

private fun children(node: Node): List<Node> = buildList {
    var child = node.firstChild
    while (child != null) { add(child); child = child.next }
}

/** A monospaced box for commands and output (iOS `CodeBox`). */
@Composable fun CodeBox(text: String, style: TextStyle = Type.caption.monospaced) {
    Box(Modifier.fillMaxWidth().heightIn(max = 240.dp).clip(RoundedRectangle(8.dp)).background(Palette.codeBackground)
        .horizontalScroll(rememberScrollState())) {
        SelectionContainer { Text(text, Modifier.padding(8.dp), style = style, color = Palette.text, softWrap = false) }
    }
}
