package com.codync.android.core

import kotlinx.serialization.json.*

/** A group or Shared Space uses the existing bot endpoints; it never owns an agent or workspace. */
data class GroupDraft(
    val id: String? = null,
    val name: String = "",
    val description: String = "",
    val members: List<String> = emptyList(),
    val remoteMembers: List<RemoteMember> = emptyList(),
    val pinned: Boolean = false,
    /** Its limits on room turns ([GROUP_LIMITS]); null from a host without them, so they aren't sent. */
    val limits: Map<String, Limit>? = null,
    val isSharedSpace: Boolean = false,
) {
    fun body(roster: List<Bot>): JsonObject {
        val picked = members.distinct().map { id ->
            requireNotNull(roster.firstOrNull { it.id == id && !it.deleted && it.kind != "group" }) {
                "A member is no longer available. Remove it before saving."
            }
        }
        val seenRemote = mutableSetOf<String>()
        val remotes = remoteMembers.filter { it.address.isNotBlank() && seenRemote.add(it.address.lowercase()) }
        require(picked.isNotEmpty() || remotes.isNotEmpty()) { "Choose at least one bot." }
        val defaultTitle = (picked.map(Bot::name) + remotes.map(RemoteMember::name)).joinToString(", ")
        return buildJsonObject {
            id?.let { put("id", it) }
            put("kind", "group")
            put("name", name.trim().ifEmpty { defaultTitle })
            put("description", description.trim())
            put("members", JsonArray(picked.map { JsonPrimitive(it.id) }))
            if (remotes.isNotEmpty() || id != null) {
                put("remoteMembers", WireJson.encodeToJsonElement(remotes))
            }
            put("pinned", pinned)
            limits?.let { put("limits", WireJson.encodeToJsonElement(it)) }
        }
    }

    companion object {
        fun from(bot: Bot): GroupDraft {
            require(bot.kind == "group")
            return GroupDraft(
                id = bot.id,
                name = bot.name,
                description = bot.description,
                members = bot.members,
                remoteMembers = bot.remoteMembers,
                pinned = bot.pinned,
                limits = bot.limits,
                isSharedSpace = bot.isSharedSpace,
            )
        }
    }
}

