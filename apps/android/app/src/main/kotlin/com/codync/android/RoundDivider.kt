package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/** What a hairline beside a round's title keeps, however long the title is. */
private val HairlineWidth = 16.dp

/** Where a round of a conversation's page begins (iOS `RoundDivider`): what it is about, how it stands and what it is held
 *  to, between two hairlines; under it the records it began with. */
@Composable internal fun RoundDivider(round: RoundInfo) {
    Column(Modifier.fillMaxWidth().padding(top = Space.s16, bottom = Space.s4)) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val titleWidth = maxWidth - (HairlineWidth + Space.s12) * 2
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                Hairline(Modifier.weight(1f))
                RoundTitle(round.topic, round.state, Type.footnote.semibold, Modifier.widthIn(max = titleWidth), round.level, heads = true)
                Hairline(Modifier.weight(1f))
            }
        }
        val count = round.carries.size
        if (count > 0) FoldLine(
            if (count == 1) tr("Carries the last round's record") else fill(tr("Carries the last {count} rounds' records"), "count" to count.toString()),
            onOpen = { Analytics.capture(AnalyticsEvent.ConversationUnfolded(FoldedRows.Records, count)) }) {
            for (before in round.carries) RoundTitle(before.topic, before.state, Type.footnote, Modifier.padding(bottom = Space.s4))
        }
    }
}

@Composable private fun Hairline(modifier: Modifier) = Box(modifier.height(1.dp).background(Palette.border))

/** What a round is about and how it stands, on one line. Too long for it, what it is about gives way; the rest is never cut.
 *  [heads]: what follows it is that round. */
@Composable private fun RoundTitle(topic: String?, state: RoundState?, topicStyle: TextStyle, modifier: Modifier, level: HeldLevel? = null, heads: Boolean = false) {
    // One label for the whole line: a merged node otherwise reports only its first text.
    val label = listOfNotNull(topic, state?.let { tr(it.label) }, level?.let { tr(it.label) }).joinToString(" ")
    Row(modifier.clearAndSetSemantics { contentDescription = label; if (heads) heading() },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        topic?.let { Text(it, Modifier.weight(1f, fill = false), style = topicStyle, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        state?.let { Text(tr(it.label), style = Type.footnote, color = if (it == RoundState.Failed) Palette.danger else Palette.secondary, maxLines = 1) }
        level?.let { HeldLevelMark(it) }
    }
}
