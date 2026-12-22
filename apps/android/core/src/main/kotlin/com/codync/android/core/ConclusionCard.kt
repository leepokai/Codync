package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** One side's conclusion of an exchange (`data.reports` of the message that exchange ended with): [home] the side it is
 *  of, [to] and [from] that side and the other one by name. [historyOnly]: kept there, never told to its side.
 *  [through]: the exchange, which both sides' conclusions of one share. [foldable]: long enough to fold. */
data class RoundReport(val home: String, val text: String, val through: Long, val to: String? = null, val from: String? = null,
    val topic: String? = null, val level: String? = null, val historyOnly: Boolean = false, val failed: Boolean = false, val foldable: Boolean = false)

/** What one exchange came to (iOS `ConclusionCard`): both sides' conclusions of it on one card. [topic]: null when no
 *  side named one, and the card is called Conclusion. */
data class ConclusionCard(val topic: String?, val failed: Boolean, val parts: List<Part>) {
    /** [topic] and [level]: said again under the first part only where they differ from it. [same]: its words are those of
     *  the message above it. */
    data class Part(val report: RoundReport, val topic: String?, val level: ConversationLevel?, val same: Boolean)

    val through: Long get() = parts.first().report.through
}

/** The cards of the conclusions kept on this message, one for each exchange. */
val Entry.conclusionCards: List<ConclusionCard> get() = (data["reports"] as? JsonArray).orEmpty().mapNotNull { item ->
    val report = item as? JsonObject ?: return@mapNotNull null
    RoundReport(report.word("home").orEmpty(), report.word("text") ?: return@mapNotNull null, report.word("through")?.toLongOrNull() ?: 0,
        report.word("to"), report.word("from"), report.word("topic"), report.word("level"), historyOnly = report.word("delivery") == "history",
        failed = report.word("failed") == "true", foldable = report.word("foldable") == "true")
}.groupBy { it.through }.values.map { conclusionCard(it, data.word("text")) }

/** The card of a conclusion with no page to open, which its capsule shows in place. */
fun Conclusion.card(failed: Boolean): ConclusionCard =
    conclusionCard(listOf(RoundReport("", text, 0, to, from, topic, level, failed = failed)), above = null)

/** [round]: the conclusions of one exchange. [above]: the text of the message it ended with. */
private fun conclusionCard(round: List<RoundReport>, above: String?): ConclusionCard {
    val topic = round.firstNotNullOfOrNull { it.topic }
    return ConclusionCard(topic, round.any { it.failed }, round.mapIndexed { i, report ->
        ConclusionCard.Part(report, report.topic.takeIf { it != topic },
            ConversationLevel.of(report.level).takeUnless { i > 0 && report.level == round.first().level }, report.text.trim() == above?.trim())
    })
}
