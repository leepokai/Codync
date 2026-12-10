package com.codync.android

import org.commonmark.node.Code
import org.commonmark.node.Link
import org.commonmark.node.Node
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text

/**
 * Recover literal ** pairs left by CommonMark at punctuation/space boundaries.
 * The pairing rule matches iOS MarkdownInline.
 */
internal object MarkdownStrong {
    private data class Delimiter(
        val node: Text,
        val index: Int,
        val sourceIndex: Int,
        val line: Int,
        val canOpen: Boolean,
        val canClose: Boolean,
    )

    fun recover(parent: Node, source: String) {
        if (parent is StrongEmphasis || parent is Code) return
        val children = generateSequence(parent.firstChild) { it.next }.toList()
        children.forEach { recover(it, source) }
        val tokens = children.filterIsInstance<Text>().flatMap { delimiters(it, source) }
        // Working backwards leaves earlier offsets in a shared Text node intact.
        for ((start, end) in pairs(tokens).asReversed()) wrap(start, end)
    }

    /** Same line, something between them, and each side allowed by its boundary. */
    private fun pairs(tokens: List<Delimiter>): List<Pair<Delimiter, Delimiter>> {
        val pairs = mutableListOf<Pair<Delimiter, Delimiter>>()
        var opening: Delimiter? = null
        for (token in tokens) {
            val start = opening
            if (start != null && start.line == token.line && token.sourceIndex > start.sourceIndex + 2 && token.canClose) {
                pairs.add(start to token)
                opening = null
            } else {
                opening = token.takeIf { it.canOpen }
            }
        }
        return pairs
    }

    private fun delimiters(node: Text, source: String): List<Delimiter> {
        val span = node.sourceSpans.singleOrNull() ?: return emptyList()
        val offset = span.inputIndex
        val literal = node.literal
        // An escape or entity changes the text's bytes: the parser owns those cases.
        if (source.substring(offset, offset + span.length) != literal) return emptyList()
        val result = mutableListOf<Delimiter>()
        var index = 0
        while (index + 1 < literal.length) {
            if (literal[index] == '*' && literal[index + 1] == '*') {
                val raw = offset + index
                var escape = raw
                while (escape > 0 && source[escape - 1] == '\\') escape--
                if (source.getOrNull(raw - 1) != '*' && source.getOrNull(raw + 2) != '*' && (raw - escape) % 2 == 0) {
                    val before = if (raw > 0) source.codePointBefore(raw) else null
                    val after = source.getOrNull(raw + 2)
                    result.add(Delimiter(
                        node, index, raw, span.lineIndex,
                        canOpen = after != null && !after.isWhitespace() && opens(before, inLink = node.parent is Link),
                        canClose = before != null && closes(before),
                    ))
                }
                index += 2
            } else index++
        }
        return result
    }

    private fun wrap(start: Delimiter, end: Delimiter) {
        val strong = StrongEmphasis("**")
        val prefix = start.node.literal.substring(0, start.index)
        val suffix = end.node.literal.substring(end.index + 2)
        start.node.insertAfter(strong)
        if (start.node === end.node) {
            strong.appendChild(Text(start.node.literal.substring(start.index + 2, end.index)))
        } else {
            strong.appendChild(Text(start.node.literal.substring(start.index + 2)))
            var next = strong.next
            while (next != null && next !== end.node) {
                val following = next.next
                strong.appendChild(next)
                next = following
            }
            strong.appendChild(Text(end.node.literal.substring(0, end.index)))
            end.node.unlink()
        }
        strong.insertAfter(Text(suffix))
        start.node.literal = prefix
    }

    /**
     * An ASCII letter, digit or opening bracket before ** is code (`f(**kwargs)`, `a**(b)`, `{**a}`),
     * except a link label's own `[`.
     */
    private fun opens(before: Int?, inLink: Boolean): Boolean = when {
        before == null -> true
        before < 128 && Character.isLetterOrDigit(before) -> false
        before == '('.code || before == '{'.code -> false
        before == '['.code -> inLink
        else -> true
    }

    /**
     * The boundaries CommonMark rejects in generated replies: whitespace, punctuation or a symbol
     * (a code span's closing backtick, `C++`) right before the closing **.
     */
    private fun closes(before: Int): Boolean = Character.isWhitespace(before) || when (Character.getType(before).toByte()) {
        Character.CONNECTOR_PUNCTUATION, Character.DASH_PUNCTUATION,
        Character.START_PUNCTUATION, Character.END_PUNCTUATION,
        Character.INITIAL_QUOTE_PUNCTUATION, Character.FINAL_QUOTE_PUNCTUATION,
        Character.OTHER_PUNCTUATION, Character.MATH_SYMBOL, Character.CURRENCY_SYMBOL,
        Character.MODIFIER_SYMBOL, Character.OTHER_SYMBOL -> true
        else -> false
    }
}
