package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder

/**
 * One of a bot's group reply threads at work (`bot.replyThreads`, desktop `ReplyThread`): it answers in [group] (a
 * group bot's id), takes none of the bot's seats and has no task. Its row sits in the Details' Threads card, outside the limit.
 */
@Serializable
data class ReplyThread(
    val group: String,
    /** [WorkStatus.Working], or [WorkStatus.NeedsYou] while a card waits on the user in the group. */
    val status: WorkStatus,
    /** What it does now, in the host's words; empty until it says. */
    val activity: String = "",
    /** When it started (ms); null when the host doesn't say. */
    val startedAt: Long? = null,
)

/**
 * A bot's `replyThreads`, read leniently: none from a host before them, and one this app can't read (no group, a
 * status other than working or needs you) is left out rather than failing the bot.
 */
internal object ReplyThreadsSerializer : KSerializer<List<ReplyThread>> {
    private val list = ListSerializer(ReplyThread.serializer())
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<ReplyThread>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<ReplyThread> {
        val json = decoder as? JsonDecoder ?: return list.deserialize(decoder)
        return (json.decodeJsonElement() as? JsonArray).orEmpty().mapNotNull { item ->
            runCatching { json.json.decodeFromJsonElement(ReplyThread.serializer(), item) }.getOrNull()
                ?.takeIf { it.group.isNotEmpty() && it.status.live }
        }
    }
}
