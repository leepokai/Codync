package com.codync.android

import com.codync.android.core.WireJson
import kotlinx.serialization.json.JsonElement

/** Complete members of the top-level `data` object in [head]. A member the head cuts off is dropped, and so is the rest. */
internal fun completeDataFields(head: String): Map<String, JsonElement> {
    var i = 0
    while (i < head.length && head[i].isWhitespace()) i++
    if (i >= head.length || head[i] != '{') return emptyMap()
    i++
    while (i < head.length) {
        while (i < head.length && (head[i].isWhitespace() || head[i] == ',')) i++
        if (i >= head.length || head[i] == '}') break
        if (head[i] != '"') break
        val key = readJsonString(head, i) ?: return emptyMap()
        i = key.next
        while (i < head.length && head[i].isWhitespace()) i++
        if (i >= head.length || head[i] != ':') return emptyMap()
        i++
        while (i < head.length && head[i].isWhitespace()) i++
        if (i >= head.length) return emptyMap()
        if (key.text == "data" && head[i] == '{') return readCompleteObject(head, i)
        i = skipJsonValue(head, i) ?: return emptyMap()
    }
    return emptyMap()
}

/** Complete members of the object that starts at [start], stopping at the first value [text] does not finish. */
private fun readCompleteObject(text: String, start: Int): Map<String, JsonElement> {
    val fields = LinkedHashMap<String, JsonElement>()
    var i = start + 1
    while (i < text.length) {
        while (i < text.length && (text[i].isWhitespace() || text[i] == ',')) i++
        if (i >= text.length || text[i] == '}') break
        if (text[i] != '"') break
        val key = readJsonString(text, i) ?: break
        i = key.next
        while (i < text.length && text[i].isWhitespace()) i++
        if (i >= text.length || text[i] != ':') break
        i++
        while (i < text.length && text[i].isWhitespace()) i++
        if (i >= text.length) break
        val value = readCompleteElement(text, i) ?: break
        fields[key.text] = value.element
        i = value.next
    }
    return fields
}

private class JsonSlice(val element: JsonElement, val next: Int)

/** The JSON value at [start], or null when [text] ends inside it. */
private fun readCompleteElement(text: String, start: Int): JsonSlice? {
    val end = skipJsonValue(text, start) ?: return null
    val element = try {
        WireJson.parseToJsonElement(text.substring(start, end))
    } catch (_: Exception) {
        return null
    }
    return JsonSlice(element, end)
}

/** The index just after the JSON value at [start], or null when [text] ends inside it. */
private fun skipJsonValue(text: String, start: Int): Int? = when (text.getOrNull(start)) {
    '"' -> readJsonString(text, start)?.next
    '{', '[' -> skipJsonContainer(text, start)
    else -> {
        var i = start
        while (i < text.length && text[i] != ',' && text[i] != '}' && text[i] != ']' && !text[i].isWhitespace()) i++
        if (i == start) null else i
    }
}

/** What the walk over a payload slice expects next. */
private const val JSON_NAME = 0
private const val JSON_COLON = 1
private const val JSON_VALUE = 2
private const val JSON_SEPARATOR = 3

/**
 * [payload], the front of a stored row that a bounded read cut off, closed so that it parses: the fields it holds whole
 * are kept, a string the cut falls inside keeps the part that arrived, and the objects and arrays still open are shut.
 * A cut inside a name, a number or a literal drops what was being read, and a cut inside an escape sequence keeps the
 * string only as far as its last whole escape (`\u00` cannot be closed into a string). So what is left is always whole
 * fields. This is what lets a sheet read a bounded slice of a row that is longer than [PER_MESSAGE_CHARS] instead of
 * the whole row.
 */
internal fun closedPayloadSlice(payload: String): String {
    val open = StringBuilder()
    var expect = JSON_VALUE
    var inString = false
    var name = false
    var bare = false
    // Where a string the cut falls inside safely ends: the whole of it, or the last character before a cut escape.
    var stringEnd = payload.length
    // Where the string's last whole escape starts, so a high surrogate that lost its pair is not left behind.
    var escapeStart = -1
    // The longest front of [payload] that ends between two values, and the containers open where it ends.
    var safe = 0
    var safeOpen = ""
    fun boundary(at: Int) {
        if (at > safe) { safe = at; safeOpen = open.toString() }
    }
    var index = 0
    while (index < payload.length) {
        val c = payload[index]
        if (inString) {
            when (c) {
                '\\' -> {
                    val escape = escapeLength(payload, index)
                    if (escape == 0) {
                        // The cut landed inside this escape. `\u00` cannot stand in a string, so the value keeps the
                        // text before it and ends there.
                        stringEnd = index
                        break
                    }
                    escapeStart = index
                    index += escape
                    continue
                }
                '"' -> {
                    inString = false
                    if (name) expect = JSON_COLON else { expect = JSON_SEPARATOR; boundary(index + 1) }
                }
            }
            index++
            continue
        }
        when (c) {
            '"' -> { inString = true; name = expect == JSON_NAME; bare = false }
            '{' -> { open.append('{'); expect = JSON_NAME }
            '[' -> { open.append('['); expect = JSON_VALUE }
            ':' -> { expect = JSON_VALUE; bare = false }
            ',' -> { boundary(index); expect = if (open.lastOrNull() == '{') JSON_NAME else JSON_VALUE; bare = false }
            '}', ']' -> {
                if (open.isEmpty()) return payload
                open.deleteCharAt(open.lastIndex)
                expect = JSON_SEPARATOR
                bare = false
                boundary(index + 1)
            }
            ' ', '\n', '\r', '\t' -> if (bare) { bare = false; expect = JSON_SEPARATOR; boundary(index) }
            else -> if (expect == JSON_VALUE) bare = true
        }
        index++
    }
    // A cut inside a value's string keeps the value as far as it arrived, escapes aside; anywhere else the row's last
    // whole field is what still parses.
    if (inString && !name) {
        var end = stringEnd
        // A `\u` escape of a high surrogate that ends the string cannot be encoded back without its pair: keep the
        // text before it rather than a string the decoder refuses.
        if (escapeStart >= 0 && escapeStart + 6 == end && payload[escapeStart + 1] == 'u') {
            val code = payload.substring(escapeStart + 2, end).toIntOrNull(16)
            if (code != null && code in 0xD800..0xDBFF) end = escapeStart
        }
        return payload.substring(0, end) + '"' + closers(open)
    }
    return payload.substring(0, safe) + closers(safeOpen)
}

/**
 * Characters of the escape sequence at [start], which is a backslash: 2 for `\"` and the other one-character escapes, 6
 * for `\uXXXX`. 0 when [text] ends inside it, or its digits are not hex, so the sequence cannot stand in a string.
 */
private fun escapeLength(text: String, start: Int): Int {
    if (start + 1 >= text.length) return 0
    return when (text[start + 1]) {
        '"', '\\', '/', 'b', 'f', 'n', 'r', 't' -> 2
        'u' -> {
            if (start + 6 > text.length) return 0
            val digits = text.substring(start + 2, start + 6)
            if (digits.all { it.isDigit() || it in 'a'..'f' || it in 'A'..'F' }) 6 else 0
        }
        else -> 0
    }
}

/** The characters that shut the objects and arrays in [open], innermost first. */
private fun closers(open: CharSequence): String = buildString {
    for (index in open.indices.reversed()) append(if (open[index] == '{') '}' else ']')
}

internal class JsonToken(val text: String, val next: Int)

internal fun readJsonString(text: String, start: Int): JsonToken? {
    if (start >= text.length || text[start] != '"') return null
    val out = StringBuilder()
    var i = start + 1
    while (i < text.length) {
        val c = text[i]
        if (c == '"') return JsonToken(out.toString(), i + 1)
        if (c != '\\') {
            out.append(c)
            i++
            continue
        }
        if (i + 1 >= text.length) return null
        when (val escaped = text[i + 1]) {
            '"', '\\', '/' -> { out.append(escaped); i += 2 }
            'n' -> { out.append('\n'); i += 2 }
            't' -> { out.append('\t'); i += 2 }
            'r' -> { out.append('\r'); i += 2 }
            'u' -> {
                if (i + 6 > text.length) return null
                val code = text.substring(i + 2, i + 6).toIntOrNull(16) ?: return null
                out.append(code.toChar())
                i += 6
            }
            else -> return null
        }
    }
    return null
}

/** The index just after the object or array that starts at [start], or null when [text] ends inside it. */
internal fun skipJsonContainer(text: String, start: Int): Int? {
    var depth = 0
    var inString = false
    var escaped = false
    var i = start
    while (i < text.length) {
        val c = text[i]
        if (inString) {
            if (escaped) escaped = false
            else if (c == '\\') escaped = true
            else if (c == '"') inString = false
        } else when (c) {
            '"' -> inString = true
            '{', '[' -> depth++
            '}', ']' -> {
                depth--
                if (depth == 0) return i + 1
            }
        }
        i++
    }
    return null
}
