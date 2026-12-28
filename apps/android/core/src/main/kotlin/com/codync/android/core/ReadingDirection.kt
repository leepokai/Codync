package com.codync.android.core

/**
 * Which way a text reads: its first letter decides, as `dir="auto"` does on the desktop, so Arabic and Hebrew read from the
 * right without a setting (iOS `ReadingDirection`). Code (between backticks) always reads from the left, and doesn't count.
 */
object ReadingDirection {
    fun isRightToLeft(text: String): Boolean {
        var at = 0
        while (at < text.length) {
            val point = text.codePointAt(at)
            when {
                // An escaped backtick opens no code.
                text.startsWith("\\`", at) || text.startsWith("\\\\", at) -> at += 2
                point == '`'.code -> at = afterBackticks(text, at)
                else -> when (Character.getDirectionality(point)) {
                    Character.DIRECTIONALITY_LEFT_TO_RIGHT -> return false
                    Character.DIRECTIONALITY_RIGHT_TO_LEFT, Character.DIRECTIONALITY_RIGHT_TO_LEFT_ARABIC -> return true
                    else -> at += Character.charCount(point)
                }
            }
        }
        return false
    }

    /** Where to read on from the backticks at [start]: past the code that as many of them close, or past them alone when nothing does. */
    private fun afterBackticks(text: String, start: Int): Int {
        val opening = endOfBackticks(text, start)
        var run = text.indexOf('`', opening)
        while (run >= 0) {
            val end = endOfBackticks(text, run)
            if (end - run == opening - start) return end
            run = text.indexOf('`', end)
        }
        return opening
    }

    private fun endOfBackticks(text: String, start: Int): Int {
        var end = start
        while (end < text.length && text[end] == '`') end++
        return end
    }
}

val MarkdownBlocks.Block.isRightToLeft: Boolean
    get() = when (this) {
        is MarkdownBlocks.Block.Paragraph -> ReadingDirection.isRightToLeft(text)
        is MarkdownBlocks.Block.Heading -> ReadingDirection.isRightToLeft(text)
        is MarkdownBlocks.Block.Bullet -> ReadingDirection.isRightToLeft(text)
        is MarkdownBlocks.Block.Quote -> ReadingDirection.isRightToLeft(text)
        is MarkdownBlocks.Block.Table -> ReadingDirection.isRightToLeft((header + rows.flatten()).joinToString("\n"))
        is MarkdownBlocks.Block.Code, MarkdownBlocks.Block.Rule -> false
    }
