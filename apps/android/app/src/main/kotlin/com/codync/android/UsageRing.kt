package com.codync.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.PlanRing
import com.codync.android.design.*

/**
 * How much of its plan the account a thread runs on has used, as a ring with the percent inside (iOS `UsageRing`,
 * Claude's header ring): ink while there is room, amber near the limit, coral used up; grey with a dashed track while
 * the reading is out of date.
 */
@Composable internal fun UsageRing(plan: PlanRing, size: Dp = 24.dp, modifier: Modifier = Modifier) {
    val tint = if (plan.outOfDate) Palette.secondary else plan.level.tint
    val track = Palette.accentDim
    val label = tr("Usage")
    val value = plan.line(translator()) + if (plan.outOfDate) ", ${tr("Out of date")}" else ""
    Box(modifier.size(size).clearAndSetSemantics { contentDescription = "$label, $value" }, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(size)) {
            val width = maxOf(2.dp.toPx(), this.size.width / 10)
            val inset = width / 2
            val arc = Size(this.size.width - width, this.size.height - width)
            val dash = if (plan.outOfDate) PathEffect.dashPathEffect(floatArrayOf(2.dp.toPx(), 2.dp.toPx())) else null
            drawArc(track, 0f, 360f, false, Offset(inset, inset), arc, style = Stroke(width, pathEffect = dash))
            drawArc(tint, -90f, 360f * plan.percent / 100, false, Offset(inset, inset), arc, style = Stroke(width, cap = StrokeCap.Round))
        }
        // It grows with the reader's text only while its corners stay inside the line; three digits have no room to.
        FixedTextSize(if (plan.percent < 100) 1.4f else 1f) {
            Text(plan.percent.toString(), style = Type.system((size.value * 0.38f)).semibold.monospacedDigit, color = tint, maxLines = 1)
        }
    }
}

/** Its color, the ring's and a plan window's bar: ink, amber, coral. */
internal val PlanRing.Level.tint: Color @Composable @ReadOnlyComposable get() = when (this) {
    PlanRing.Level.Low -> Palette.text
    PlanRing.Level.Near -> Palette.attention
    PlanRing.Level.Exhausted -> Palette.dotFailed
}
