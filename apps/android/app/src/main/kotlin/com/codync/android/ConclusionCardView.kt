package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** The message a capsule led to, whose conclusion shows whole (iOS `ledTo`). */
internal val LocalLedTo = compositionLocalOf<String?> { null }

/** What each exchange came to stays on the message it ended with (iOS `RoundReports`), close under it and apart from the
 *  next one. */
@Composable internal fun RoundReports(entry: Entry) {
    val unfolded = LocalLedTo.current == entry.id
    for (card in entry.conclusionCards) key(card.through) { ConclusionCardView(card, Modifier.padding(top = Space.s6, bottom = Space.s14), unfolded) }
}

/** The card of one exchange (iOS `ConclusionCardView`): what it was about, whose conclusion it is, held below Allow whose
 *  words they are too, then its words. [unfolded]: shown whole, however long. */
@Composable internal fun ConclusionCardView(card: ConclusionCard, modifier: Modifier = Modifier, unfolded: Boolean = false) {
    Column(modifier.fillMaxWidth().background(Palette.field, RoundedRectangle(Radius.l)).padding(Space.s16), verticalArrangement = Arrangement.spacedBy(Space.s16)) {
        card.parts.forEachIndexed { i, part ->
            key(part.report.home) {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                        if (i == 0) Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                            Symbol(if (card.failed) "exclamationmark.triangle.fill" else "checkmark.circle", Modifier.padding(top = Space.s2), size = 17.dp,
                                tint = if (card.failed) Palette.danger else Palette.text)
                            Text(card.topic ?: tr("Conclusion"), Modifier.semantics { heading() }, style = Type.headline, color = Palette.text)
                        }
                        ConclusionLine(part, topped = card.topic != null, failed = i == 0 && card.failed)
                    }
                    if (!part.same) ConclusionText(part.report, unfolded)
                }
            }
        }
    }
}

/** Under the title: whose conclusion it is, and held below Allow whose words they are and at what level. [topped]: the
 *  title is the topic, so this says that it is the conclusion. */
@Composable private fun ConclusionLine(part: ConclusionCard.Part, topped: Boolean, failed: Boolean) {
    val report = part.report
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s2), itemVerticalAlignment = Alignment.CenterVertically) {
        if (failed) Text(tr("Failed"), style = Type.footnote, color = Palette.danger)
        report.to?.let { to ->
            val whose = if (report.historyOnly) "$to · ${tr("History only")}" else if (topped) "${tr("Conclusion")} → $to" else "→ $to"
            Text(listOfNotNull(whose, part.topic).joinToString(" · "), style = Type.footnote, color = Palette.secondary)
        }
        part.level?.let { held ->
            val from = report.from
            if (from == null) HeldLevelMark(held) else Row(horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                Symbol(held.symbol, Modifier.padding(top = Space.s4), size = 11.dp, tint = Palette.secondary)
                Text(fill(tr("From {name}, at {level}"), "name" to from, "level" to tr(held.label)), style = Type.footnote, color = Palette.secondary)
            }
        }
        if (part.same) Text("↑ ${tr("Same as the message above")}", style = Type.footnote, color = Palette.secondary)
    }
}

/** A conclusion's words, as a message's; a long one folds. */
@Composable private fun ConclusionText(report: RoundReport, unfolded: Boolean) {
    var expanded by remember { mutableStateOf(unfolded) }
    LaunchedEffect(unfolded) { if (unfolded) expanded = true }
    val words = @Composable { MarkdownText(report.text) }
    if (report.foldable) MessageFold(expanded, toggle = { expanded = !expanded }, content = words) else words()
}
