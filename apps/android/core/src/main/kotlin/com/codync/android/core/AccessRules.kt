package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder

/**
 * The name of an access level on the one scale (`deny < read < ask < auto < allow`), untranslated. A word this app
 * doesn't know reads as Deny, never wider than it is.
 */
fun accessLevelName(access: String): String = when (access) {
    "read" -> "Read only"
    "ask" -> "Ask for every request"
    "auto" -> "Auto"
    "allow" -> "Allow"
    else -> "Deny"
}

/**
 * One group of the computer's access rules (`accessRules`): who may reach it, by kind of sender. Read-only on phones:
 * the table is changed on the computer (`setAccessRules` is loopback only).
 */
@Serializable
data class AccessGroup(
    /** `cloud`, `session`, `app` or `computer`; a kind this app doesn't know is left out when read. */
    val kind: String,
    /** The network a `computer` group is for. */
    val network: String? = null,
    @Serializable(with = AccessRowsSerializer::class) val rows: List<AccessRule> = emptyList(),
) {
    companion object {
        /** The kinds this app reads. */
        val KINDS = setOf("cloud", "session", "app", "computer")
    }
}

/** The cloud, session and app rows, in order, as the Network page's "Who may do what here" card lists them; each
 * network's computers are in its own rules card. */
fun List<AccessGroup>.ownRows(): List<AccessRule> = filter { it.kind != "computer" }.flatMap { it.rows }

/** Any rule the user (or the migration) set: every row but a catch-all the host marks as its default (CodyncKit hasRules). */
fun List<AccessGroup>.hasRules(): Boolean = ownRows().any { !it.isDefault }

/** One row: `from` (`cloud:*`, `cloud:<clientId>`, `session:*`, `session:<address>`, `app:<id>`, `<agent>@<computer>`) to a bot, a session or `*`. */
@Serializable
data class AccessRule(
    val from: String,
    val to: String,
    val access: String = "deny",
    /** Its sender's name where the host knows one (a cloud assistant's address, an app's name). */
    val label: String? = null,
    /** The bot's or the app's name when [to] names one. */
    val toLabel: String? = null,
    /** `app`: [to] is an outside app, whose threads this sender writes to. */
    val toKind: String? = null,
    /** A group's catch-all at its default, as the host says: no rule of the user's. */
    @SerialName("default") val isDefault: Boolean = false,
) {
    /** How it reads: "{from} → {to}", [tr] translating the words for any sender or bot. */
    fun describe(tr: (String) -> String): String {
        val sender = when (from) {
            "cloud:*" -> tr("Any assistant")
            "session:*" -> tr("Any session")
            else -> label ?: from.removePrefix("cloud:").removePrefix("session:").removePrefix("app:")
        }
        val target = if (to == "*") tr("any bot") else toLabel ?: to
        return "$sender → $target"
    }

    /** Whether it goes from one outside app to another: the row says so, beside a bot of the same name. */
    val goesToApp: Boolean get() = toKind == "app"

    /** Its level's name, untranslated. */
    val levelName: String get() = accessLevelName(access)
}

/** The access rules, read leniently: anything but a list is none, and a group of a kind this app doesn't know is left out. */
internal object AccessGroupsSerializer : KSerializer<List<AccessGroup>> {
    private val list = LenientList(AccessGroup.serializer())
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<AccessGroup>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<AccessGroup> = list.deserialize(decoder).filter { it.kind in AccessGroup.KINDS }
}

internal object AccessRowsSerializer : KSerializer<List<AccessRule>> by LenientList(AccessRule.serializer())

/** A list where one item this app can't read is left out, never the whole list; anything but a list is empty. */
private class LenientList<T>(private val item: KSerializer<T>) : KSerializer<List<T>> {
    private val list = ListSerializer(item)
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<T>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<T> {
        val json = decoder as? JsonDecoder ?: return list.deserialize(decoder)
        return (json.decodeJsonElement() as? JsonArray).orEmpty()
            .mapNotNull { runCatching { json.json.decodeFromJsonElement(item, it) }.getOrNull() }
    }
}
