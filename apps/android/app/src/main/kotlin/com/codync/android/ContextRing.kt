package com.codync.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.WorkContext
import com.codync.android.core.fill
import com.codync.android.design.*

/** How full a thread's conversation is, as a ring with the percent inside (iOS `ContextRing`, Claude's header ring): ink
 *  while there is room, amber near the window's end. */
@Composable internal fun ContextRing(context: WorkContext, size: Dp = 24.dp, modifier: Modifier = Modifier) {
    val tint = if (context.nearFull) Palette.attention else Palette.text
    val track = Palette.accentDim
    val label = tr("Context")
    val value = fill(tr("{percent}% full"), "percent" to context.percent.toString())
    Box(modifier.size(size).clearAndSetSemantics { contentDescription = "$label, $value" }, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(size)) {
            val width = maxOf(2.dp.toPx(), this.size.width / 10)
            val inset = width / 2
            val arc = Size(this.size.width - width, this.size.height - width)
            drawArc(track, 0f, 360f, false, Offset(inset, inset), arc, style = Stroke(width))
            drawArc(tint, -90f, 360f * context.percent / 100, false, Offset(inset, inset), arc, style = Stroke(width, cap = StrokeCap.Round))
        }
        Text(context.percent.toString(), style = Type.system((size.value * 0.38f)).semibold.monospacedDigit, color = tint, maxLines = 1)
    }
}
