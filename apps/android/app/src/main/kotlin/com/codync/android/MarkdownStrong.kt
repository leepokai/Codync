package com.codync.android

import org.commonmark.node.Code
import org.commonmark.node.Node
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text

/** Recover literal ** pairs left by CommonMark at punctuation/space boundaries (iOS MarkdownInline). */
internal object MarkdownStrong {
    private data class Delimiter(val node: Text, val index: Int, val sourceIndex: Int, val line: Int)

    fun recover(parent: Node, source: String) {
        if (parent is StrongEmphasis || parent is Code) return
        val children = generateSequence(parent.firstChild) { it.next }.toList()
        children.forEach { recover(it, source) }
        val tokens = children.filterIsInstance<Text>().flatMap { delimiters(it, source) }
        val pairs = mutableListOf<Pair<Delimiter, Delimiter>>()
        var opening: Delimiter? = null
        for (token in tokens) {
            val start = opening
            val last = source.getOrNull(token.sourceIndex - 1)
            if (start != null && start.line == token.line && token.sourceIndex > start.sourceIndex + 2 &&
                last != null && (last.isWhitespace() || isPunctuation(last))) {
                pairs.add(start to token)
                opening = null
            } else {
                opening = token.takeIf { source.getOrNull(it.sourceIndex + 2)?.isWhitespace() == false }
            }
        }
        // Working backwards leaves earlier offsets in a shared Text node intact.
        for ((start, end) in pairs.asReversed()) wrap(start, end)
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
                    result.add(Delimiter(node, index, raw, span.lineIndex))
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

    private fun isPunctuation(char: Char): Boolean = when (char.category) {
        CharCategory.CONNECTOR_PUNCTUATION, CharCategory.DASH_PUNCTUATION,
        CharCategory.START_PUNCTUATION, CharCategory.END_PUNCTUATION,
        CharCategory.INITIAL_QUOTE_PUNCTUATION, CharCategory.FINAL_QUOTE_PUNCTUATION,
        CharCategory.OTHER_PUNCTUATION -> true
        else -> false
    }
}
