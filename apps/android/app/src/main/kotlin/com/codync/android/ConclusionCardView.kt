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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** What a side of a page handed on, where it did (iOS `ConclusionCardView`): whose chat or thread it went to, the level it
 *  is held to, then its words. */
@Composable internal fun ConclusionCardView(conclusion: Conclusion, modifier: Modifier = Modifier) {
    Column(modifier.conclusionSurface(), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                Symbol("checkmark.circle", Modifier.padding(top = Space.s2), size = 17.dp, tint = Palette.text)
                Text(tr("Conclusion"), Modifier.semantics { heading() }, style = Type.headline, color = Palette.text)
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s2), itemVerticalAlignment = Alignment.CenterVertically) {
                Text("→ ${conclusion.to}", style = Type.footnote, color = Palette.secondary)
                conclusion.level?.let { HeldLevelMark(it) }
            }
        }
        ConclusionWords(conclusion)
    }
}

/** The ground of what came of a round. */
@Composable internal fun Modifier.conclusionSurface(): Modifier =
    fillMaxWidth().background(Palette.field, RoundedRectangle(Radius.l)).padding(Space.s16)

/** Its words, as a message's; long ones fold. */
@Composable private fun ConclusionWords(conclusion: Conclusion) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    val words = @Composable { MarkdownText(conclusion.text) }
    if (conclusion.foldable) MessageFold(expanded, toggle = { expanded = !expanded }, content = words) else words()
}
