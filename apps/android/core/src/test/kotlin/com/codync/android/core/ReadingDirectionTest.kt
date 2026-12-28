package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Test

class ReadingDirectionTest {
    /** The iOS test (`ReadingDirectionTests`) has the same cases. */
    @Test fun `a text reads the way its first letter does`() {
        val fromRight = mapOf(
            "Hello, world" to false,
            "مرحبا Codync" to true,
            "שלום" to true,
            "Codync مرحبا" to false,
            "**1.** مرحبا" to true,
            "`npm test` يشغّل الاختبارات" to true,
            "``npm test`` مرحبا" to true,
            "``a ` b`` مرحبا" to true,
            "\\`مرحبا\\` Codync" to true,
            "` مرحبا" to true,
            "` Codync مرحبا" to false,
            "```\nnpm test\n```\nمرحبا" to true,
            "你好" to false,
            "2026 🎉" to false,
            "" to false,
        )
        assertEquals(fromRight, fromRight.mapValues { (text, _) -> ReadingDirection.isRightToLeft(text) })
    }

    @Test fun `each block of a reply reads its own way`() {
        val blocks = MarkdownBlocks.parse("مرحبا\n\n- قائمة\n\nIn English\n\n```\nمرحبا\n```\n\n| اسم | Size |\n|---|---|\n| a | 1 |")
        assertEquals(listOf(true, true, false, false, true), blocks.map { it.isRightToLeft })
    }
}
