package com.codync.android

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive

/** What keeps bots from sharing a group, or the group from being made. */
internal enum class GroupBarrier(override val wire: String) : CatalogValue {
    Update("update"), Apart("apart"), Account("account"), Kept("kept"), Offline("offline")
}

/** What came of choosing a new group chat's computer, where there are several (`group_placed`). */
internal sealed interface GroupPlacement {
    /** [chosen]: the user picked the computer, not the form. */
    data class Made(val chosen: Boolean) : GroupPlacement
    data class Failed(val chosen: Boolean) : GroupPlacement
    data class Blocked(val why: GroupBarrier) : GroupPlacement

    val properties: Map<String, JsonElement> get() = when (this) {
        is Made -> mapOf("outcome" to JsonPrimitive("made"), "chosen" to JsonPrimitive(chosen))
        is Failed -> mapOf("outcome" to JsonPrimitive("failed"), "chosen" to JsonPrimitive(chosen))
        is Blocked -> mapOf("outcome" to JsonPrimitive("blocked"), "why" to JsonPrimitive(why.wire))
    }
}
