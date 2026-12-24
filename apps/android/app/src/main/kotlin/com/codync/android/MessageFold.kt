package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.codync.android.design.*

/** The desktop's folded height. */
private val FoldedHeight = 128.dp

/** A long message in a conversation between bots: folded, its first lines fade out above Show more; unfolded, Show less
 *  closes it (desktop `MessageFold`, iPhone `MessageFold`). */
@Composable fun MessageFold(expanded: Boolean, toggle: () -> Unit, content: @Composable () -> Unit) {
    val rowWillToggle = LocalRowWillToggle.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Box(Modifier.animateContentSize(Motion.layoutSize).then(if (expanded) Modifier
            else Modifier.heightIn(max = FoldedHeight).clipToBounds().fadeOut().wrapContentHeight(Alignment.Top, unbounded = true))) {
            content()
        }
        Row(Modifier.plainButton { rowWillToggle(); toggle() }.padding(vertical = Space.s4), horizontalArrangement = Arrangement.spacedBy(Space.s4),
            verticalAlignment = Alignment.CenterVertically) {
            Text(if (expanded) tr("Show less") else tr("Show more"), style = Type.caption.copy(fontWeight = FontWeight.Medium), color = Palette.secondary)
            Symbol(if (expanded) "chevron.up" else "chevron.down", size = 9.dp, tint = Palette.secondary)
        }
    }
}

/** Opaque down to the middle, then clear at the bottom edge. */
private val Fade = Brush.verticalGradient(0.5f to Palette.black, 1f to Color.Transparent)

private fun Modifier.fadeOut(): Modifier = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    drawRect(Fade, blendMode = BlendMode.DstIn)
}
