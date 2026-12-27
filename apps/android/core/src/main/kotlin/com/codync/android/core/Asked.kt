package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** One of those a message asks or a capsule leads to (iOS `Asked`): [bot] whose avatar marks it, [state] how its answer
 *  stands. */
data class Asked(val id: String, val name: String, val bot: String? = null, val state: RoundState? = null)

internal fun JsonObject.asked(field: String): List<Asked> = (this[field] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
    .map { Asked(it.word("id").orEmpty(), it.word("name").orEmpty(), it.word("bot"), RoundState.of(it.word("state"))) }

/** Whom this message asks (`data.request`). */
val Entry.asked: List<Asked> get() = (data["request"] as? JsonObject)?.asked("to").orEmpty()

/** Whom [entry] of this chat asks: nobody to name on a page of two, where it is the other one. */
fun Bot.askedBy(entry: Entry): List<Asked> = if (conversation != null && conversation.sides.size < 3) emptyList() else entry.asked

/** Whether the message was written in its bot's own chat, not here. */
val Entry.fromChat: Boolean get() = data.word("fromChat") == "true"

/** Those a capsule of several shows, how many [more] there are, and then how many of all have [answered]. */
data class Several(val shown: List<Asked>, val more: Int, val answered: Int)

fun List<Asked>.several(): Several =
    Several(take(SHOWN), (size - SHOWN).coerceAtLeast(0), count { it.state != null && it.state != RoundState.Waiting })

private const val SHOWN = 3

/** One who answers in a group or on a page now ([Bot.answering]), or, not [working] yet, comes after the others: [sumsUp],
 *  with what they said. [bot]: whose avatar marks it; [needsYou]: a card of its waits on the user. */
@Serializable
data class Answering(val id: String = "", val name: String = "", val bot: String? = null, val working: Boolean = false,
    val sumsUp: Boolean = false, val activity: String? = null, val startedAt: Long? = null, val needsYou: Boolean = false)
