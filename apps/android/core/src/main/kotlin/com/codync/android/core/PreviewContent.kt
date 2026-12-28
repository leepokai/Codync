package com.codync.android.core

import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException

/** The longest run one line of a text preview draws; a longer line continues on the next. */
private const val LINE_CHARS = 2_000

/** A text file's lines as its preview lists them, or null when it isn't UTF-8 text. */
fun previewLines(bytes: ByteArray): List<String>? = try {
    Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString().lineSequence()
        .flatMap { line -> if (line.length <= LINE_CHARS) listOf(line) else line.chunked(LINE_CHARS) }.toList()
} catch (_: CharacterCodingException) { null }

/** Whether a file starts as a PDF does; anything else never reaches the renderer. */
fun isPdf(head: ByteArray): Boolean = head.size >= 5 && String(head, 0, 5, Charsets.US_ASCII) == "%PDF-"
