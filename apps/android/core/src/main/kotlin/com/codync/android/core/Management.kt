package com.codync.android.core

import kotlinx.serialization.json.*

/** A group uses the existing bot endpoints; it never owns an agent or workspace. */
data class GroupDraft(
    val id: String? = null,
    val name: String = "",
    val description: String = "",
    val members: List<String> = emptyList(),
    /** The bots of other computers; null where the computer takes none (`hello.groupsAcross`), so they aren't sent. */
    val remote: List<RemoteBot>? = null,
    val pinned: Boolean = false,
    /** Its limits on room turns ([GROUP_LIMITS]); null from a host without them, so they aren't sent. */
    val limits: Map<String, Limit>? = null,
) {
    fun body(roster: List<Bot>): JsonObject {
        val picked = members.distinct().map { id ->
            requireNotNull(roster.firstOrNull { it.id == id && !it.deleted && it.kind != "group" }) {
                "A member is no longer available. Remove it before saving."
            }
        }
        val elsewhere = remote.orEmpty()
        require(picked.isNotEmpty() || elsewhere.isNotEmpty()) { "Choose at least one bot." }
        return buildJsonObject {
            id?.let { put("id", it) }
            put("kind", "group")
            put("name", OneLine.text(name.trim().ifEmpty { (picked.map { it.name } + elsewhere.map { it.name }).joinToString(", ") }))
            put("description", description.trim())
            put("members", JsonArray(picked.map { JsonPrimitive(it.id) }))
            remote?.let { all -> put("remoteMembers", JsonArray(all.map { buildJsonObject { put("id", it.id) } })) }
            put("pinned", pinned)
            limits?.let { put("limits", WireJson.encodeToJsonElement(it)) }
        }
    }

    companion object {
        fun from(bot: Bot): GroupDraft {
            require(bot.kind == "group")
            return GroupDraft(bot.id, OneLine.text(bot.name), bot.description, bot.members, bot.remoteMembers.ifEmpty { null }, bot.pinned, bot.limits)
        }
    }
}

