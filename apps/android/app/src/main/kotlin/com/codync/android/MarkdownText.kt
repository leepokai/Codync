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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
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
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import coil3.ImageLoader
import com.codync.android.core.MarkdownBlocks
import com.codync.android.core.MarkdownBlocks.Block
import com.codync.android.core.ReadingDirection
import com.codync.android.core.isRightToLeft
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import org.commonmark.ext.autolink.AutolinkExtension
import org.commonmark.ext.autolink.AutolinkType
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.HardLineBreak
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.Link
import org.commonmark.node.LinkReferenceDefinition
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
    val blocks = remember(source) { MarkdownBlocks.parse(source).map { it to it.isRightToLeft } }
    val fromRight = remember(source) { ReadingDirection.isRightToLeft(source) }
    val content: @Composable () -> Unit = {
        Reading(fromRight) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                for ((block, blockFromRight) in blocks) Reading(blockFromRight) {
                    // One that reads the other way than the message takes the width, to start at its own edge.
                    if (blockFromRight == fromRight) MarkdownBlock(block, color)
                    else Box(Modifier.fillMaxWidth()) { MarkdownBlock(block, color) }
                }
            }
        }
    }
    if (selectable) SelectionContainer(content = content) else content()
}

/** Lays [content] out for text read from the right, or from the left, whatever the phone's own language. */
@Composable private fun Reading(fromRight: Boolean, content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalLayoutDirection provides if (fromRight) LayoutDirection.Rtl else LayoutDirection.Ltr, content = content)

@Composable private fun MarkdownBlock(block: Block, ink: Color) {
    val code = Palette.field
    val links = markdownLinks()
    when (block) {
        is Block.Paragraph -> Text(inline(block.text, code, links), style = Type.body, color = ink)
        is Block.Heading -> Text(inline(block.text, code, links), style = when (block.level) {
            1 -> Type.title3.bold; 2 -> Type.headline; else -> Type.subheadline.bold
        }, color = ink)
        is Block.Bullet -> Row(Modifier.padding(start = Space.s16 * block.depth), horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Text(block.marker, style = Type.body.monospacedDigit, color = Palette.secondary)
            Text(inline(block.text, code, links), style = Type.body, color = ink)
        }
        Block.Rule -> Box(Modifier.padding(vertical = Space.s4).fillMaxWidth().height(1.dp).background(Palette.border))
        is Block.Table -> MarkdownTable(block, code, ink)
        is Block.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(Palette.border))
            Text(inline(block.text, code, links), Modifier.padding(start = Space.s10), style = Type.body, color = Palette.secondary)
        }
        is Block.Code -> Box(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.s)).background(Palette.codeBackground)
            .horizontalScroll(rememberScrollState())) {
            // text-fit-ok: it scrolls sideways
            Text(block.text, Modifier.padding(Space.s10), style = Type.footnote.monospaced, color = Palette.text, softWrap = false)
        }
    }
}

/** A table: a bold header and hairlines between rows, scrolling sideways when wide. */
@Composable private fun MarkdownTable(table: Block.Table, code: Color, ink: Color) {
    val links = markdownLinks()
    val columns = maxOf(table.header.size, table.rows.maxOfOrNull { it.size } ?: 0)
    val rows = listOf(table.header) + table.rows
    Box(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = Space.s2)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s16)) {
            for (column in 0 until columns) Column(Modifier.width(IntrinsicSize.Max), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                for ((index, row) in rows.withIndex()) {
                    if (index > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(Palette.border))
                    Text(inline(row.getOrElse(column) { "" }, code, links), Modifier.heightIn(min = 22.dp),
                        // text-fit-ok: the table scrolls sideways
                        style = if (index == 0) Type.body.semibold else Type.body, color = ink, softWrap = false)
                }
            }
        }
    }
}

// Bare addresses become links through commonmark's autolink extension (addresses with a scheme only: no `www.` guesses
// or mail), which leaves out trailing punctuation and unbalanced closing brackets, and nothing in code or a link's label.
private val inlineParser = Parser.builder()
    .extensions(listOf(StrikethroughExtension.create(), AutolinkExtension.builder().linkTypes(AutolinkType.URL).build()))
    .includeSourceSpans(IncludeSourceSpans.BLOCKS_AND_INLINES).build()

/** What a tap on a reply's link does: one for a Markdown link, one for an address written out bare. */
internal class MarkdownLinks(val markdown: LinkInteractionListener, val bare: LinkInteractionListener)

/**
 * Opens a reply's link and records `link_opened` as `markdown`, or `bare_url` for a bare address (iOS
 * `MarkdownText`'s links). With no app for the link (no browser or mail app) the tap records
 * `link_open_failed` instead of crashing.
 */
@Composable private fun markdownLinks(): MarkdownLinks {
    val uriHandler = LocalUriHandler.current
    return remember(uriHandler) {
        fun opening(link: OutboundLink) = LinkInteractionListener {
            val _ = runCatching { uriHandler.open((it as LinkAnnotation.Url).url, link) }
                .onFailure { Analytics.capture(AnalyticsEvent.LinkOpenFailed(link)) }
        }
        MarkdownLinks(opening(OutboundLink.Markdown), opening(OutboundLink.BareUrl))
    }
}

/** Whether a link opens anywhere (web or mail): a path on the computer can't open on the phone (#779). URL schemes ignore case. */
private fun isWebLink(destination: String) =
    listOf("http://", "https://", "mailto:").any { destination.startsWith(it, ignoreCase = true) }

/**
 * Inline Markdown: links and bare web addresses underlined (the theme is monochrome), inline code on
 * a soft tint. Only web and mail links stay links: a path on the computer can't open on the phone (#779).
 */
internal fun inline(source: String, codeTint: Color, onLink: MarkdownLinks?): AnnotatedString {
    // Inline only: indentation would otherwise read as a code block.
    val inlineSource = MarkdownBareLinks.protect(source.lines().joinToString("\n") { it.trimStart() })
    val document = inlineParser.parse(inlineSource)
    if ("**" in inlineSource) MarkdownStrong.recover(document, inlineSource)
    return buildAnnotatedString {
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
                // The autolink extension's link starts at the address itself, a Markdown one at its `[` or `<`.
                val bare = node.sourceSpans.firstOrNull()?.let { inlineSource.startsWith("http", it.inputIndex, ignoreCase = true) } == true
                pushLink(LinkAnnotation.Url(link, TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline)), if (bare) onLink?.bare else onLink?.markdown))
            }
            when (node) {
                is org.commonmark.node.Text -> append(node.literal)
                is Code -> append(node.literal)
                is SoftLineBreak, is HardLineBreak -> append("\n")
                is HtmlInline -> append(node.literal)
                is org.commonmark.node.HtmlBlock -> append(node.literal.trimEnd())
                is org.commonmark.node.FencedCodeBlock -> append(node.literal.trimEnd())
                is Image -> children(node).forEach(::visit)
                else -> children(node).forEach(::visit)
            }
            if (link != null) pop()
            if (style != null) pop()
        }
        // Paragraphs of a multi-line block keep their line breaks; a link reference definition shows nothing.
        children(document).filterNot { it is LinkReferenceDefinition }.forEachIndexed { index, paragraph -> if (index > 0) append("\n\n"); visit(paragraph) }
    }
}

private fun children(node: Node): List<Node> = buildList {
    var child = node.firstChild
    while (child != null) { add(child); child = child.next }
}

/** A command, or what a call returned: wrapped, never cut (iOS `CodeBox`). */
@Composable fun CodeBox(text: String, style: TextStyle = Type.caption.monospaced, copies: Boolean = false) {
    if (!copies) return WholeBox { SelectionContainer { Text(text, style = style, color = Palette.text) } }
    val context = LocalContext.current
    val label = tr("Copy command")
    Box {
        WholeBox { SelectionContainer { Text(text, Modifier.padding(end = Space.s24), style = style, color = Palette.text) } }
        Box(Modifier.align(Alignment.TopEnd).size(32.dp).plainButton { context.copyText(label, text) }.semantics { contentDescription = label },
            contentAlignment = Alignment.Center) {
            Symbol("square.on.square", size = 14.dp, tint = Palette.secondary)
        }
    }
}

/** The most of a [WholeBox] that shows at once, the iPhone's and the desktop's too. */
private val WholeBoxLimit = 320.dp

/** Text in a well as tall as it needs, up to a limit past which it scrolls and says so: whatever it holds can be read
 *  (iOS `WholeBox`). Settled in the layout itself, so its row doesn't grow once it is drawn; by measuring it, as a
 *  `FlowRow`'s intrinsic height counts too few lines for a value that wraps beside its name. */
@Composable internal fun WholeBox(fill: Color = Palette.codeBackground, content: @Composable () -> Unit) {
    val scroll = rememberScrollState()
    Layout({
        Box(Modifier.verticalScroll(scroll).padding(horizontal = Space.s10, vertical = Space.s8)) { content() }
        Text(tr("Scroll to see all of it"), Modifier.padding(horizontal = Space.s10, vertical = Space.s6), style = Type.caption, color = Palette.tertiary)
    }, Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.s)).background(fill)) { (text, note), constraints ->
        val width = constraints.maxWidth
        val box = text.measure(Constraints(minWidth = width, maxWidth = width, maxHeight = WholeBoxLimit.roundToPx()))
        // What the scroll has left to show, known once its text is measured.
        val more = if (scroll.maxValue > 0) note.measure(constraints.copy(minWidth = 0, minHeight = 0)) else null
        layout(constraints.maxWidth, box.height + (more?.height ?: 0)) {
            box.place(0, 0)
            more?.place(0, box.height)
        }
    }
}
