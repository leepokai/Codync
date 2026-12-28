package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

// The chat notices a fallback chain posts beside its switches: a turn waiting for a limit to reset, and a model that
// reached its own limit with the next one carrying on (docs/features/agent-fallback.md).

/** How a turn waiting for a usage limit to reset stands ([ResendNotice]). */
enum class ResendState { Pending, Sent, Cancelled }

/** A turn every agent of the chain rested for, as its notice says (`resend`): its messages go out again at [at] (ms). */
data class ResendNotice(val at: Long, val state: ResendState)

/** This notice's waiting turn; null for none, or one this app can't read. */
val Entry.resend: ResendNotice? get() {
    val fields = data["resend"] as? JsonObject ?: return null
    val at = (fields["at"] as? JsonPrimitive)?.longOrNull ?: return null
    val state = when ((fields["state"] as? JsonPrimitive)?.takeIf { it.isString }?.content) {
        "pending" -> ResendState.Pending
        "sent" -> ResendState.Sent
        "cancelled" -> ResendState.Cancelled
        else -> return null
    }
    return ResendNotice(at, state)
}

/** One model of a login reached its own limit, and the next one of its agent carries on (`modelFallback`): "Fable", "Opus". */
data class ModelFallbackNotice(val agent: String, val from: String, val to: String, val resetsAt: Long?) {
    /** Its line, as a phrase and its names: "Fable reached its weekly limit; Opus carries on". */
    val phrase: FallbackPhrase get() = FallbackPhrase("{from} reached its weekly limit; {to} carries on", mapOf("from" to from, "to" to to))
}

/** This notice's model fallback; null for none, or one this app can't read. */
val Entry.modelFallback: ModelFallbackNotice? get() {
    val fields = data["modelFallback"] as? JsonObject ?: return null
    fun text(key: String) = (fields[key] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
    return ModelFallbackNotice(text("agent").orEmpty(), text("from") ?: return null, text("to") ?: return null,
        (fields["resetsAt"] as? JsonPrimitive)?.longOrNull)
}

/** Old notices without the two display names keep the host sentence, including any login and model. */
fun JsonObject.switchNote(translate: (String) -> String, clock: (Long) -> String): String? {
    fun field(key: String) = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
    if (field("fromName") == null || field("toName") == null) return null
    val label = translate(field("label") ?: return null)
    if (this["back"] == JsonPrimitive(true) || field("reason") != "usageLimit") return label
    val reset = (this["resetsAt"] as? JsonPrimitive)?.longOrNull ?: return label
    return label + " · " + fill(translate("Resets {time}"), mapOf("time" to clock(reset)))
}
