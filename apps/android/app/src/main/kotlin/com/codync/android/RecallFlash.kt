package com.codync.android

import androidx.compose.animation.core.Animatable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.Motion
import com.codync.android.design.Palette
import com.codync.android.design.reduceMotion

/** Runs [arrived] when a queued message comes back to the box [draftKey] ([recall]); the outline's flash, from 1 to 0. */
@Composable internal fun recallFlash(recall: Recall?, draftKey: String, arrived: (Recall) -> Unit): Animatable<Float, *> {
    val flash = remember { Animatable(0f) }
    val reduce = reduceMotion()
    // A recall from before this box was shown already happened: coming back to the chat doesn't replay it.
    val seen = remember { recall?.at }
    LaunchedEffect(recall?.at) {
        if (recall == null || recall.at == seen || recall.draftKey != draftKey) return@LaunchedEffect
        arrived(recall)
        if (reduce) return@LaunchedEffect
        flash.snapTo(1f)
        flash.animateTo(0f, Motion.flash())
    }
    return flash
}

/** The box's outline, its corners [radius], drawn over it while [flash] is above 0. */
@Composable internal fun Modifier.recallOutline(flash: Animatable<Float, *>, radius: Dp): Modifier {
    val ink = Palette.text
    return drawWithContent {
        drawContent()
        val alpha = flash.value * 0.5f
        if (alpha > 0f) {
            val width = 2.dp.toPx()
            drawRoundRect(ink.copy(alpha = alpha), topLeft = Offset(width / 2, width / 2), size = Size(size.width - width, size.height - width),
                cornerRadius = CornerRadius(radius.toPx()), style = Stroke(width))
        }
    }
}
