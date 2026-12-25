package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** Where a round of a conversation, or work that was handed out, stands: one set of words on every client. */
enum class RoundState(val label: String) {
    Waiting("Waiting"), Answered("Answered"), Passed("Nothing to add"), Failed("Failed"), Done("Done"), Stopped("Stopped");

    companion object {
        fun of(word: String?): RoundState? = entries.firstOrNull { it.name.lowercase() == word }
    }
}

/** A round whose record a later one began with. */
data class CarriedRound(val topic: String?, val state: RoundState?)

/** Where a round of a conversation's page begins (`data.round` of a notice), as its divider says it. [carries]: the rounds
 *  whose records it began with, oldest first. */
data class RoundInfo(val topic: String?, val state: RoundState?, val level: HeldLevel?, val carries: List<CarriedRound>)

val Entry.round: RoundInfo? get() {
    val round = (data["round"] as? JsonObject)?.takeIf { kind == "notice" } ?: return null
    val carries = (round["carries"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
        .map { CarriedRound(it.word("topic"), RoundState.of(it.word("state"))) }
    return RoundInfo(round.word("topic"), RoundState.of(round.word("state")), HeldLevel.of(round.word("level")), carries)
}

/** What a side of a page handed on to its own chat or thread, where it did (`data.conclusion` of a notice). [to]: that
 *  side by name, null when the host doesn't say; [foldable]: long enough to fold. */
data class Conclusion(val to: String?, val text: String, val level: HeldLevel?, val foldable: Boolean)

val Entry.conclusion: Conclusion? get() {
    val said = (data["conclusion"] as? JsonObject)?.takeIf { kind == "notice" } ?: return null
    return Conclusion(said.word("to"), said.word("text").orEmpty(), HeldLevel.of(said.word("level")), said.word("foldable") == "true")
}
