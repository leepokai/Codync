package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * When a bot's chat is summarized so it can go on (the host's `compaction`): by the agent on its own (off, shown as
 * Auto, the default), or by Codync early, near the limit of the agent's window, or at a size the user picked.
 */
@Serializable(with = CompactionSerializer::class)
sealed interface Compaction {
    data object Early : Compaction
    data object Proactive : Compaction
    data object NearLimit : Compaction
    data object Off : Compaction
    data class Tokens(val tokens: Long) : Compaction

    /** As its menu row and the pill show it: a phrase to translate, or a size such as "120K" shown as it is. */
    val label: String get() = when (this) {
        Off -> "Auto (default)"
        Early -> "Early"
        Proactive -> "Proactive"
        NearLimit -> "Near the limit"
        is Tokens -> sizeLabel(tokens)
    }

    /**
     * The full choice, as its menu names it: [label], except Auto with the size the agent compacts at by the user's
     * settings ([own]), which is "Default" with that size after it ("Default · 400K").
     */
    fun fullLabel(own: Long?): CompactionText = when {
        this is Tokens -> CompactionText(label, verbatim = true)
        this == Off && own != null -> CompactionText("Default", own = sizeLabel(own))
        else -> CompactionText(label)
    }

    /** A model panel's short value: a size, Auto as the agent's own size [own] (else "Auto"), another preset's name. */
    fun shortValue(own: Long?): CompactionText = when {
        this == Off -> own?.let { CompactionText(sizeLabel(it), verbatim = true) } ?: CompactionText("Auto")
        else -> fullLabel(own)
    }

    companion object {
        fun sizeLabel(tokens: Long): String = "${tokens / 1000}K"

        /** A size the user typed, in thousands of tokens ("350", "350K", "1.5k"), as tokens; null when it isn't one. */
        fun typed(text: String): Long? {
            val k = text.trim().removeSuffix("k").removeSuffix("K").trim().toDoubleOrNull() ?: return null
            // Past a billion thousands no window holds it, and the tokens would overflow when fitted.
            return if (k > 0 && k < 1e9) Math.round(k * 1000) else null
        }
    }
}

/** A [Compaction] as the apps name it: an English phrase to translate, or a size shown as it is ([verbatim]); Auto with
 *  the agent's own size also carries that size ([own], shown after "Default · "). */
data class CompactionText(val title: String, val verbatim: Boolean = false, val own: String? = null)

/** The sizes the bot's window allows (`compactionTokens`): [min] to [max] by [step], and the few a menu lists. */
@Serializable
data class CompactionTokens(val min: Long, val max: Long, val step: Long, val presets: List<Long> = emptyList()) {
    /** A typed size as one the window takes: to the nearest [step], within [min] and [max]. */
    fun fit(tokens: Long): Long {
        val step = step.coerceAtLeast(1)
        return ((tokens + step / 2) / step * step).coerceAtLeast(min).coerceAtMost(max)
    }
}

/** `"early"`, `"nearLimit"`, `"off"` or a number of tokens; a name from a newer host reads as the default (off), rather than losing the bot. */
internal object CompactionSerializer : KSerializer<Compaction> {
    override val descriptor = buildClassSerialDescriptor("Compaction")
    override fun serialize(encoder: Encoder, value: Compaction) {
        val wire = when (value) {
            Compaction.Early -> JsonPrimitive("early")
            Compaction.Proactive -> JsonPrimitive("proactive")
            Compaction.NearLimit -> JsonPrimitive("nearLimit")
            Compaction.Off -> JsonPrimitive("off")
            is Compaction.Tokens -> JsonPrimitive(value.tokens)
        }
        (encoder as JsonEncoder).encodeJsonElement(wire)
    }
    override fun deserialize(decoder: Decoder): Compaction {
        val wire = (decoder as JsonDecoder).decodeJsonElement() as? JsonPrimitive ?: return Compaction.Off
        if (!wire.isString) wire.longOrNull?.let { return Compaction.Tokens(it) }
        return when (wire.content) {
            "early" -> Compaction.Early
            "proactive" -> Compaction.Proactive
            "nearLimit" -> Compaction.NearLimit
            else -> Compaction.Off
        }
    }
}
