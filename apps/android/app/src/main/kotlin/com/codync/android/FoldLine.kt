package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.design.*

/** One quiet line that stands for the rows it opens in place (iOS `FoldLine`): centered, or [leading], at the left
 *  edge: under the message it belongs to, among what the agent did. */
@Composable internal fun FoldLine(label: String, onOpen: () -> Unit, leading: Boolean = false, expandedLabel: String = label, rows: @Composable () -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.layout(), label = "Chevron")
    val stands = tr(if (open) "Expanded" else "Collapsed")
    val rowWillToggle = LocalRowWillToggle.current
    val side = if (leading) Alignment.Start else Alignment.CenterHorizontally
    Column(Modifier.fillMaxWidth(), horizontalAlignment = side) {
        Row(Modifier.plainButton { if (!open) onOpen(); rowWillToggle(); open = !open }.semantics { stateDescription = stands }
            .padding(start = if (leading) 0.dp else Space.s10, end = Space.s10).padding(vertical = Space.s10),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Text(if (open) expandedLabel else label, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary, textAlign = if (leading) TextAlign.Start else TextAlign.Center)
            Symbol("chevron.right", Modifier.rotate(turn), size = 10.dp, tint = Palette.tertiary)
        }
        Unfolding(open) { Column(Modifier.fillMaxWidth(), horizontalAlignment = side) { rows() } }
    }
}

/** What a row of the chat opens under itself. */
@Composable internal fun Unfolding(open: Boolean, content: @Composable () -> Unit) {
    AnimatedVisibility(open, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) { content() }
}
