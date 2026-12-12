package com.codync.android

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// Test stand-ins for the mirror's SQL projections. Production reads these fields from the query.

/**
 * The [STUB_FLAG_KEYS] a whole [payload] holds, wherever it holds them. A name only appears outside a string in a
 * JSON payload (a body that mentions one has its quotes escaped), so the first mention is the field's.
 */
internal fun controlFlagsOf(payload: String): Map<String, Boolean> = STUB_FLAG_KEYS.mapNotNull { key ->
    val at = payload.indexOf("\"$key\"")
    if (at < 0) null else stubFlag(payload.substring(at, minOf(payload.length, at + FLAG_FRAGMENT_CHARS)))
}.toMap()

/**
 * The author a whole [payload] holds, wherever it holds it: the host writes who wrote a reply after its body, and a
 * quoted reply's own `author` follows it, so a bounded head or tail can miss it. A name only appears outside a string
 * in a JSON payload (a body that mentions one has its quotes escaped), so the first mention is the field's — unless it
 * sits inside the row's `replyTo`. A quote names the bot that wrote the message being answered, and a user's message
 * carries no `author` of its own (api/bots.rs), so there the first name is the quoted bot's. That row names no author.
 */
internal fun authorOf(payload: String): String? {
    val at = payload.indexOf("\"author\"")
    if (at < 0) return null
    val quote = payload.indexOf("\"replyTo\"")
    if (quote in 0 until at) return null
    return stubAuthor(payload.substring(at, minOf(payload.length, at + AUTHOR_FRAGMENT_CHARS)))
}

/** One payload as the mirror's query hands it over: whole when short, its bounded projections when not. */
internal fun storedRowFixture(payload: String): StoredRow =
    if (payload.length > PER_MESSAGE_CHARS) {
        StoredRow(payload.take(PAYLOAD_HEAD_CHARS), payload.length.toLong(), payload.takeLast(PAYLOAD_TAIL_CHARS),
            controlFlags = controlFlagsOf(payload), author = authorOf(payload), resolvedStatus = statusOf(payload),
            mediaSuffix = payload.takeLast(STUB_MEDIA_CHARS), replyTo = replyOf(payload))
    } else StoredRow(payload, payload.length.toLong())

/** The bounded quote the mirror projects from wherever the row holds it. */
private fun replyOf(payload: String): JsonObject? {
    val at = payload.indexOf("\"replyTo\"")
    if (at < 0) return null
    return stubReplyTo(payload.substring(at, minOf(payload.length, at + REPLY_TO_FRAGMENT_CHARS)))
}

/** The host's ordinary Allow option, optionally followed by Deny, in the order an approval sends them. */
internal fun approvalOptions(includeDeny: Boolean = false) = buildJsonArray {
    add(buildJsonObject { put("optionId", "allow"); put("name", "Allow"); put("kind", "allow_once") })
    if (includeDeny) add(buildJsonObject { put("optionId", "deny"); put("name", "Deny"); put("kind", "reject_once") })
}
