// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** What a capsule of such a host says in the words of today ([ConversationLink]). */
internal data class OldHostLink(val state: RoundState?, val work: Boolean, val brought: Boolean = false)

/** Such a host's capsule says how its message stands as `status`, and that it is work as its `lead`. [told]: it is on what a
 *  thread was told: an answer, [at] the message it answers, or its bot's words, which nobody answers. Read by shape: null
 *  for one of today. */
internal fun JsonObject.oldHostLink(told: Boolean, at: String?): OldHostLink? {
    val status = word("status")?.takeIf { word("state") == null } ?: return null
    if (told && at?.startsWith("exchange:") != false) return OldHostLink(null, work = false, brought = true)
    val work = word("lead") == "handedOut"
    val state = when (status) {
        "queued", "sent" -> RoundState.Waiting
        "completed" -> if (work) RoundState.Done else RoundState.Answered
        "failed" -> RoundState.Failed
        "cancelled" -> RoundState.Stopped
        else -> null
    }
    return OldHostLink(state, work, brought = told)
}

/** A conclusion in the chat or thread it came home to, which such a host sends as `data.conclusion` with whom it is `from`:
 *  whose it is, held to what, and its words where no page has them. */
internal fun Entry.oldHostHome(): ConversationLink? {
    val said = data["conclusion"] as? JsonObject ?: return null
    val from = said.word("from") ?: return null
    return ConversationLink(said.word("conversation")?.ifEmpty { null }, from, topic = said.word("topic"),
        state = if (said.word("failed") == "true") RoundState.Failed else RoundState.Answered, level = HeldLevel.of(said.word("level")),
        brought = true, words = said.word("text"))
}

/** What the exchange that ended with this message came to, which only such a host keeps on it (`data.reports`). One that was
 *  never handed on (`history`) goes to nobody, and words the message says itself aren't said again. */
val Entry.conclusionsOn: List<Conclusion> get() = (data["reports"] as? JsonArray).orEmpty().mapNotNull { item ->
    val said = item as? JsonObject ?: return@mapNotNull null
    val words = said.word("text")?.takeIf { it.trim() != data.word("text")?.trim() } ?: return@mapNotNull null
    Conclusion(said.word("to").takeIf { said.word("delivery") != "history" }, words, HeldLevel.of(said.word("level")), said.word("foldable") == "true")
}
