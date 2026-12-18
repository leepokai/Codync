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
    /** `cloud`, `session`, `app`, `computer` or `local` (this computer's own row); a kind this app doesn't know is left out when read. */
    val kind: String,
    /** The network a `computer` group is for. */
    val network: String? = null,
    @Serializable(with = AccessRowsSerializer::class) val rows: List<AccessRule> = emptyList(),
    /** Apps: the ones a rule from one app to another can name. */
    @Serializable(with = AccessTargetsSerializer::class) val targets: List<AccessTarget> = emptyList(),
    /** `local`: its level, and what it covers (English). */
    val access: String? = null,
    val detail: String? = null,
    /** `computer`: what one no rule matches gets. */
    val defaultAccess: String? = null,
    /** The level [access] or [defaultAccess] comes with; hosts whose defaults don't change send none. */
    val defaultLevel: String? = null,
) {
    companion object {
        /** The kinds this app reads. */
        val KINDS = setOf("cloud", "session", "app", "computer", "local")
    }
}

/** One of the apps a rule from one app to another can name. */
@Serializable
data class AccessTarget(val id: String)

/** A default that isn't a row of the table: its level, the one it comes with, and what it covers (English). */
data class AccessDefault(val level: String, val defaultLevel: String, val detail: String? = null) {
    /** "Default", or "Default: Auto" once changed, through [tr]. */
    fun note(tr: (String) -> String): String = defaultNote(level, defaultLevel, ::accessLevelName, tr)
}

private fun defaultNote(level: String, defaultLevel: String, name: (String) -> String, tr: (String) -> String): String =
    if (level == defaultLevel) tr("Default") else fill(tr("Default: {level}"), "level" to tr(name(defaultLevel)))

/** The cloud, session and app rows, in the host's order; each network's computers are in its own rules card. */
private fun List<AccessGroup>.ownRows(): List<AccessRule> = filter { it.kind != "computer" }.flatMap { it.rows }

/**
 * The rows the Network page's "Who may do what here" card lists: the user's own rules, then the defaults they come before.
 * An app that follows the default isn't listed, nor the default between apps while there is one app alone. From a host
 * whose defaults don't change, every row in its order.
 */
fun List<AccessGroup>.listedRows(): List<AccessRule> {
    val severalApps = any { it.targets.size > 1 }
    val rows = ownRows().filter { !it.inherited && (severalApps || it.defaultLevel == null || !it.goesToApp || it.access != it.defaultLevel) }
    return rows.filter { it.defaultLevel == null } + rows.filter { it.defaultLevel != null }
}

/** This computer's own row, between its threads and bots; null from a host without it. */
fun List<AccessGroup>.local(): AccessDefault? =
    firstOrNull { it.kind == "local" }?.let { accessDefault(it.access, it.defaultLevel, it.detail) }

/** What a computer no rule matches gets in [network]; null from a host that can't change it. */
fun List<AccessGroup>.networkDefault(network: String): AccessDefault? =
    firstOrNull { it.kind == "computer" && it.network == network }?.let { accessDefault(it.defaultAccess, it.defaultLevel) }

private fun accessDefault(level: String?, defaultLevel: String?, detail: String? = null): AccessDefault? =
    if (level == null || defaultLevel == null) null else AccessDefault(level, defaultLevel, detail)

/** Any rule the user (or the migration) set: every row but a catch-all the host marks as its default (CodyncKit hasRules). */
fun List<AccessGroup>.hasRules(): Boolean = ownRows().any { !it.isDefault } || local()?.let { it.level != it.defaultLevel } == true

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
    /** Only on Codync's own defaults, from a host that lets them change: the level each comes with. */
    val defaultLevel: String? = null,
    /** The host filled it in for an app that has no row and follows the Any app default. */
    val inherited: Boolean = false,
) {
    /** How it reads: "{from} → {to}", [tr] translating the words for any sender or bot. */
    fun describe(tr: (String) -> String): String {
        val sender = when (from) {
            "cloud:*" -> tr("Any assistant")
            "session:*" -> tr("Any session")
            "app:*" -> tr("Any app")
            else -> label ?: from.removePrefix("cloud:").removePrefix("session:").removePrefix("app:")
        }
        val target = when (to) {
            "*" -> tr("any bot")
            "app:*" -> tr("Any app")
            else -> toLabel ?: to
        }
        return "$sender → $target"
    }

    /** Whether it goes from one outside app to another: the row says so, beside a bot of the same name. */
    val goesToApp: Boolean get() = toKind == "app"

    /** Its level's name, untranslated: `allow` between apps is no freer than the app that sends. */
    val levelName: String get() = nameOf(access)

    private fun nameOf(level: String) = if (goesToApp && level == "allow") "As the sending app" else accessLevelName(level)

    /** On a default, "Default", or "Default: Deny" once changed, through [tr]; null on the user's own rule. */
    fun defaultNote(tr: (String) -> String): String? = defaultLevel?.let { defaultNote(access, it, ::nameOf, tr) }
}

/** The access rules, read leniently: anything but a list is none, and a group of a kind this app doesn't know is left out. */
internal object AccessGroupsSerializer : KSerializer<List<AccessGroup>> {
    private val list = LenientList(AccessGroup.serializer())
    override val descriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: List<AccessGroup>) = list.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): List<AccessGroup> = list.deserialize(decoder).filter { it.kind in AccessGroup.KINDS }
}

internal object AccessTargetsSerializer : KSerializer<List<AccessTarget>> by LenientList(AccessTarget.serializer())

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
