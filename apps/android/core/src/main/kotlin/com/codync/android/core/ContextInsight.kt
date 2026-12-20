package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlin.math.roundToInt

/** Last turn's cache, as the host keeps it. Counts stay on the computer. */
@Serializable
data class TurnUsage(
    val at: Long = 0,
    val inputTokens: Long = 0,
    val cachedReadTokens: Long = 0,
    val cachedWriteTokens: Long = 0,
    val outputTokens: Long = 0,
    /** `read`, `cold` or `none`. */
    val cache: String = "none",
    val hitRate: Double? = null,
) {
    /** The cache in words: a phrase to look up. */
    val cacheLine: String get() = when (cache) {
        "read" -> "Cache read"
        "cold" -> "Cache cold"
        else -> "No cache reading"
    }

    companion object {
        fun decode(value: JsonElement?): TurnUsage? {
            val fields = value as? JsonObject ?: return null
            return TurnUsage(
                at = fields.long("at") ?: 0,
                inputTokens = fields.long("inputTokens") ?: 0,
                cachedReadTokens = fields.long("cachedReadTokens") ?: 0,
                cachedWriteTokens = fields.long("cachedWriteTokens") ?: 0,
                outputTokens = fields.long("outputTokens") ?: 0,
                cache = fields.text("cache") ?: "none",
                hitRate = fields.double("hitRate"),
            )
        }
    }
}

/** The live cache TTL of the bot's current session. */
@Serializable
data class CacheTtlHead(
    val warmFor: Long? = null,
    val coldAfter: Long? = null,
    val source: String? = null,
) {
    companion object {
        fun decode(value: JsonElement?): CacheTtlHead? {
            val fields = value as? JsonObject ?: return null
            return CacheTtlHead(fields.long("warmFor"), fields.long("coldAfter"), fields.text("source"))
        }
    }
}

/** One occupancy point of a session. */
@Serializable
data class OccupancyPoint(val at: Long = 0, val used: Long = 0, val size: Long = 0)

/** One event that changed the window. */
@Serializable
data class ContextEvent(
    val at: Long = 0,
    val kind: String = "",
    val usedBefore: Long? = null,
    val sizeBefore: Long? = null,
    val usedAfter: Long? = null,
    val sizeAfter: Long? = null,
    val cache: String? = null,
) {
    val id: String get() = "$at-$kind"
}

/** One path the agent touched. */
@Serializable
data class FileActivity(
    val path: String = "",
    val read: Int = 0,
    val written: Int = 0,
    val searched: Int = 0,
    val added: Int = 0,
    val removed: Int = 0,
    val incomplete: Boolean = false,
) {
    val id: String get() = path
}

/** One command the agent ran. */
@Serializable
data class CommandExecution(
    val title: String? = null,
    val status: String? = null,
    val command: String? = null,
    val durationMs: Long? = null,
    val incomplete: Boolean = false,
    val at: Long = 0,
) {
    val id: String get() = "$at-${command ?: title.orEmpty()}"
}

/** One row of a bot's family: its chat, or one of its threads. */
@Serializable
data class FamilyRow(
    val id: String = "",
    val kind: String = "",
    val name: String? = null,
    val status: String? = null,
    val context: WorkContext? = null,
)

/** What a Context sheet shows, from `sessionContext`. */
@Serializable
data class SessionContext(
    val occupancy: WorkContext? = null,
    val lastTurn: TurnUsage? = null,
    val sessionHitRate: Double? = null,
    val ttl: CacheTtlHead? = null,
    val compactions: Int? = null,
    val snapshotBytes: Long? = null,
    val compaction: Int? = null,
    val rebasePending: Boolean = false,
    val cache: String = "none",
    val series: List<OccupancyPoint> = emptyList(),
    val events: List<ContextEvent> = emptyList(),
    val files: List<FileActivity> = emptyList(),
    val commands: List<CommandExecution> = emptyList(),
    val family: List<FamilyRow> = emptyList(),
) {
    companion object {
        /** `sessionContext`'s answer; missing or unreadable fields are none, never a failed sheet. */
        fun decode(value: JsonElement): SessionContext {
            val fields = value as? JsonObject ?: return SessionContext()
            return SessionContext(
                occupancy = occupancy(fields["occupancy"]),
                lastTurn = TurnUsage.decode(fields["lastTurn"]),
                sessionHitRate = fields.double("sessionHitRate"),
                ttl = CacheTtlHead.decode(fields["ttl"]),
                compactions = fields.int("compactions"),
                snapshotBytes = fields.long("snapshotBytes"),
                compaction = fields.int("compaction"),
                rebasePending = fields.bool("rebasePending") ?: false,
                cache = fields.text("cache") ?: "none",
                series = fields.list("series") { OccupancyPoint(it.long("at") ?: 0, it.long("used") ?: 0, it.long("size") ?: 0) },
                events = fields.list("events") { event ->
                    ContextEvent(event.long("at") ?: 0, event.text("kind").orEmpty(), event.long("usedBefore"),
                        event.long("sizeBefore"), event.long("usedAfter"), event.long("sizeAfter"), event.text("cache"))
                },
                files = fields.list("files") { file ->
                    FileActivity(file.text("path").orEmpty(), file.int("read") ?: 0, file.int("written") ?: 0,
                        file.int("searched") ?: 0, file.int("added") ?: 0, file.int("removed") ?: 0, file.bool("incomplete") ?: false)
                },
                commands = fields.list("commands") { command ->
                    CommandExecution(command.text("title"), command.text("status"), command.text("command"),
                        command.long("durationMs"), command.bool("incomplete") ?: false, command.long("at") ?: 0)
                },
                family = fields.list("family") { row ->
                    FamilyRow(row.text("id").orEmpty(), row.text("kind").orEmpty(), row.text("name"), row.text("status"), occupancy(row["context"]))
                },
            )
        }
    }
}

/** One day's tokens of a range. */
@Serializable
data class UsageInsightDay(
    val day: Long = 0,
    val turns: Int = 0,
    val cachedReadTokens: Long = 0,
    val cachedWriteTokens: Long = 0,
    val inputTokens: Long = 0,
    val outputTokens: Long = 0,
    val billedInput: Long = 0,
) {
    val id: Long get() = day
}

/** Tokens and cache of a range, from `usageInsight`. */
@Serializable
data class UsageInsight(
    val days: Int = 7,
    val turns: Int = 0,
    val knownTurns: Int = 0,
    val cachedReadTokens: Long = 0,
    val cachedWriteTokens: Long = 0,
    val inputTokens: Long = 0,
    val outputTokens: Long = 0,
    val billedInput: Long = 0,
    val hitRate: Double? = null,
    val byDay: List<UsageInsightDay> = emptyList(),
) {
    /** Billed input in a few characters: `176k`. */
    val billedLine: String get() = compactCount(billedInput)

    companion object {
        fun decode(value: JsonElement): UsageInsight {
            val fields = value as? JsonObject ?: return UsageInsight()
            val cachedRead = fields.long("cachedReadTokens") ?: 0
            val cachedWrite = fields.long("cachedWriteTokens") ?: 0
            val input = fields.long("inputTokens") ?: 0
            return UsageInsight(
                days = fields.int("days") ?: 7,
                turns = fields.int("turns") ?: 0,
                knownTurns = fields.int("knownTurns") ?: 0,
                cachedReadTokens = cachedRead,
                cachedWriteTokens = cachedWrite,
                inputTokens = input,
                outputTokens = fields.long("outputTokens") ?: 0,
                billedInput = fields.long("billedInput") ?: 0,
                hitRate = fields.double("hitRate"),
                byDay = fields.list("byDay") { day ->
                    val read = day.long("cachedReadTokens") ?: 0
                    val write = day.long("cachedWriteTokens") ?: 0
                    val uncached = day.long("inputTokens") ?: 0
                    UsageInsightDay(day.long("day") ?: 0, day.int("turns") ?: 0, read, write, uncached,
                        day.long("outputTokens") ?: 0, day.long("billedInput") ?: (read + write + uncached))
                },
            )
        }
    }
}

/** A bot's `context`, lenient: one this app can't read is none, never a lost bot. */
internal object BotContextSerializer : KSerializer<WorkContext?> {
    private val plain = WorkContext.serializer().nullable
    override val descriptor = plain.descriptor
    override fun serialize(encoder: Encoder, value: WorkContext?) = plain.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): WorkContext? {
        val json = decoder as? JsonDecoder ?: return plain.deserialize(decoder)
        return occupancy(json.decodeJsonElement())
    }
}

/** A bot's `lastTurn`, lenient: one this app can't read is none, never a lost bot. */
internal object BotLastTurnSerializer : KSerializer<TurnUsage?> {
    private val plain = TurnUsage.serializer().nullable
    override val descriptor = plain.descriptor
    override fun serialize(encoder: Encoder, value: TurnUsage?) = plain.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): TurnUsage? {
        val json = decoder as? JsonDecoder ?: return plain.deserialize(decoder)
        val value = json.decodeJsonElement()
        return if (value is JsonNull) null else TurnUsage.decode(value)
    }
}

/** A bot's `cacheTtl`, lenient: one this app can't read is none, never a lost bot. */
internal object BotCacheTtlSerializer : KSerializer<CacheTtlHead?> {
    private val plain = CacheTtlHead.serializer().nullable
    override val descriptor = plain.descriptor
    override fun serialize(encoder: Encoder, value: CacheTtlHead?) = plain.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): CacheTtlHead? {
        val json = decoder as? JsonDecoder ?: return plain.deserialize(decoder)
        val value = json.decodeJsonElement()
        return if (value is JsonNull) null else CacheTtlHead.decode(value)
    }
}

private fun occupancy(value: JsonElement?): WorkContext? {
    val fields = value as? JsonObject ?: return null
    val used = fields.long("used") ?: return null
    val size = fields.long("size") ?: return null
    return WorkContext(used, size).takeIf { it.size > 0 }
}

private fun JsonObject.long(key: String) = (this[key] as? JsonPrimitive)?.longOrNull
private fun JsonObject.int(key: String) = long(key)?.toInt()
private fun JsonObject.double(key: String) = (this[key] as? JsonPrimitive)?.doubleOrNull
private fun JsonObject.bool(key: String) = (this[key] as? JsonPrimitive)?.booleanOrNull
private fun <T> JsonObject.list(key: String, row: (JsonObject) -> T): List<T> =
    (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(row) }

/** `{percent}% cache hit`, rounded as iOS does. */
fun cacheHitLine(rate: Double, tr: (String) -> String): String =
    fill(tr("{percent}% cache hit"), "percent" to (rate * 100).roundToInt().toString())
