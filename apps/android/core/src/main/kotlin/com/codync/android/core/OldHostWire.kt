// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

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
