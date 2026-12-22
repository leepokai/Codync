package com.codync.android.core

import kotlinx.serialization.Serializable

/** What the host says of Compact while idle's time and size (`idleCompactionAdvice`), in English: the menu translates it. */
@Serializable
data class IdleAdvice(val time: Time, val size: Size, val minutes: Minutes) {
    /** The recommended time ([text]: "55 minutes", "When you come back") and why; what later ones cost ([past], soonest
     *  first: the last one a time reaches holds). */
    @Serializable data class Time(val text: String, val reason: String, val past: List<Cost> = emptyList())
    /** What waiting [minutes] or longer costs. */
    @Serializable data class Cost(val minutes: Int, val note: String)
    /** The recommended size ([tokens], null while it follows a window not known yet) and why; what one [under] another costs. */
    @Serializable data class Size(val tokens: Long? = null, val reason: String, val under: Under)
    /** What a size smaller than [tokens] costs. */
    @Serializable data class Under(val tokens: Long, val note: String)
    /** The times the user may pick: the few a menu lists, and the bounds of one they type. */
    @Serializable data class Minutes(val min: Int, val max: Int, val presets: List<Int> = emptyList()) {
        /** What the user typed, held to the bounds; null for anything that isn't a time. */
        fun typed(text: String): Int? = text.trim().toDoubleOrNull()?.takeIf { it > 0 && it < 1e9 }
            ?.let { Math.round(it).toInt().coerceIn(min, max) }
    }

    /** What a time ([minutes]), or a size ([tokens]), of the user's own costs, a phrase to translate; null where nothing. */
    fun costOf(minutes: Int): String? = time.past.lastOrNull { minutes >= it.minutes }?.note
    fun costOf(tokens: Long): String? = size.under.note.takeIf { tokens < size.under.tokens }

    /** The time as its row shows it: "Recommended · 55 minutes", or the user's [own] with what it costs. [tr]: the app's language. */
    fun timeText(own: Int?, tr: (String) -> String): String =
        if (own == null) recommended(tr(time.text), tr) else withCost(minutesLabel(own, tr), costOf(own), tr)
    /** The size, said the same way. */
    fun sizeText(own: Long?, tr: (String) -> String): String = when {
        own != null -> withCost(Compaction.sizeLabel(own), costOf(own), tr)
        size.tokens != null -> recommended(Compaction.sizeLabel(size.tokens), tr)
        else -> tr("Recommended")
    }

    companion object {
        /** [minutes] in words: "90 minutes", whole hours as "2 hours". */
        fun minutesLabel(minutes: Int, tr: (String) -> String): String {
            val (count, one, more) = if (minutes % 60 == 0) Triple(minutes / 60, "1 hour", "{count} hours") else Triple(minutes, "1 minute", "{count} minutes")
            return if (count == 1) tr(one) else fill(tr(more), "count" to "$count")
        }
        private fun recommended(value: String, tr: (String) -> String) = fill(tr("Recommended · {value}"), "value" to value)
        private fun withCost(value: String, cost: String?, tr: (String) -> String) = if (cost == null) value else "$value · ${tr(cost)}"
    }
}
