package com.codync.android

// Test stand-in for the mirror's SQL projection. Production reads these fields from the query.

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
