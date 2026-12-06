package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder

/**
 * One of a bot's group chats at work (`bot.groupChats`, desktop `GroupChat`): it answers in [group] (a
 * group bot's id), takes none of the bot's seats and has no task. Its row sits in the Details' Threads card, outside the limit.
 */
@Serializable
data class GroupChat(
    val group: String,
    /** [WorkStatus.Working], or [WorkStatus.NeedsYou] while a card waits on the user in the group. */
    val status: WorkStatus,
    /** What it does now, in the host's words; empty until it says. */
    val activity: String = "",
    /** When it started (ms); null when the host doesn't say. */
    val startedAt: Long? = null,
)

/**
 * A bot's `groupChats`, read leniently: none from a host before them, and one this app can't read (no group, a
 * status other than working or needs you) is left out rather than failing the bot.
 */
internal object GroupChatsSerializer : KSerializer<List<GroupChat>> {
    private val list = ListSerializer(GroupChat.serializer())
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<GroupChat>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<GroupChat> {
        val json = decoder as? JsonDecoder ?: return list.deserialize(decoder)
        return (json.decodeJsonElement() as? JsonArray).orEmpty().mapNotNull { item ->
            runCatching { json.json.decodeFromJsonElement(GroupChat.serializer(), item) }.getOrNull()
                ?.takeIf { it.group.isNotEmpty() && it.status.live }
        }
    }
}
