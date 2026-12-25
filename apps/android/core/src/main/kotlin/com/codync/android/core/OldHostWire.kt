// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** What a capsule of such a host says in the words of today ([ConversationLink]). */
internal data class OldHostLink(val state: RoundState?, val work: Boolean)

/** Such a host's capsule says how its message stands as `status`, and that it is work as its `lead`. Read by shape: null for
 *  one of today. */
internal fun JsonObject.oldHostLink(): OldHostLink? {
    val status = word("status")?.takeIf { word("state") == null } ?: return null
    val work = word("lead") == "handedOut"
    val state = when (status) {
        "queued", "sent" -> RoundState.Waiting
        "completed" -> if (work) RoundState.Done else RoundState.Answered
        "failed" -> RoundState.Failed
        "cancelled" -> RoundState.Stopped
        else -> null
    }
    return OldHostLink(state, work)
}

/** What the exchange that ended with this message came to, which only such a host keeps on it (`data.reports`). One that was
 *  never handed on (`history`) goes to nobody, and words the message says itself aren't said again. */
val Entry.conclusionsOn: List<Conclusion> get() = (data["reports"] as? JsonArray).orEmpty().mapNotNull { item ->
    val said = item as? JsonObject ?: return@mapNotNull null
    val words = said.word("text")?.takeIf { it.trim() != data.word("text")?.trim() } ?: return@mapNotNull null
    Conclusion(said.word("to").takeIf { said.word("delivery") != "history" }, words, HeldLevel.of(said.word("level")), said.word("foldable") == "true")
}
