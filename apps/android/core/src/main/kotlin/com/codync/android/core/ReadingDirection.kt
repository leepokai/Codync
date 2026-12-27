package com.codync.android.core

/**
 * Which way a text reads: its first letter decides, as `dir="auto"` does on the desktop, so Arabic and Hebrew read from the
 * right without a setting (iOS `ReadingDirection`). Code (between backticks) always reads from the left, and doesn't count.
 */
object ReadingDirection {
    fun isRightToLeft(text: String): Boolean {
        var inCode = false
        for (point in text.codePoints()) {
            if (point == '`'.code) inCode = !inCode
            if (inCode) continue
            when (Character.getDirectionality(point)) {
                Character.DIRECTIONALITY_LEFT_TO_RIGHT -> return false
                Character.DIRECTIONALITY_RIGHT_TO_LEFT, Character.DIRECTIONALITY_RIGHT_TO_LEFT_ARABIC -> return true
            }
        }
        return false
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
