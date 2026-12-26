// Hosts before 2.66.0: goes when VersionMismatch.MIN_HOST reaches 2.66.0.
package com.codync.android.core

import kotlinx.serialization.json.JsonObject

/** How the talk a capsule of such a host leads to stands: it says how its message does, as `status`. Read by shape: null
 *  for one of today. */
internal fun JsonObject.oldHostState(): RoundState? = when (word("status")) {
    "queued", "sent" -> RoundState.Waiting
    "completed" -> RoundState.Answered
    "failed" -> RoundState.Failed
    "cancelled" -> RoundState.Stopped
    else -> null
}
