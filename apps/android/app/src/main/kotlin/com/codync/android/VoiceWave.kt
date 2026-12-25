package com.codync.android

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.codync.android.design.Palette
import com.codync.android.design.reduceMotion
import kotlin.math.pow

/**
 * Your voice as it is recorded, over all the width there is (iOS `VoiceWave`): bars as tall as it is loud come in beside
 * the newest sound and move away from it, a quiet moment is a dot, and both ends fade out. Until there is sound for all of
 * it, dots. With animations removed nothing moves: a still row of dots brightens with the voice.
 */
@Composable internal fun VoiceWave(level: Float, modifier: Modifier) {
    val still = reduceMotion()
    val track = remember { VoiceTrack() }
    var now by remember { mutableLongStateOf(0L) }
    if (!still) LaunchedEffect(Unit) { while (true) withFrameMillis { now = it } }
    val ink = Palette.text
    Canvas(modifier) {
        val bar = 3.dp.toPx(); val step = 5.dp.toPx(); val fade = 24.dp.toPx()
        val moved = if (still) 0f else track.advance(now, level)
        for (i in 0..(size.width / step).toInt() + 1) {
            val amount = if (still) 0f else track.loudness(i)
            val x = size.width + bar - (i + moved) * step
            val height = bar + amount * (size.height - bar)
            val strength = 0.3f + 0.6f * if (still) VoiceTrack.loudnessOf(level) else (amount * 4).coerceAtMost(1f)
            val end = (minOf(x, size.width - x) / fade).coerceIn(0f, 1f)
            // The newest sound is beside the stop button, on whichever side that is.
            val left = (if (layoutDirection == LayoutDirection.Rtl) size.width - x else x) - bar / 2
            drawRoundRect(ink.copy(alpha = strength * end), Offset(left, (size.height - height) / 2), Size(bar, height), CornerRadius(bar / 2))
        }
    }
}

/** The loudness of the last few seconds, one value a bar (iOS `VoiceTrack`). */
internal class VoiceTrack {
    /** Oldest first. */
    private val bars = ArrayDeque<Float>()
    /** The loudest moment of the bar being recorded, and when it started. */
    private var peak = 0f
    private var start: Long? = null

    /** Takes in [level] at [now] (ms); how far the bars have moved toward the next one's place, 0…1. */
    fun advance(now: Long, level: Float): Float {
        // Off screen for a moment: it goes on from now.
        var begun = start?.takeIf { now - it in 0..1_000 } ?: now
        peak = maxOf(peak, loudnessOf(level))
        while (now - begun >= SLOT_MS) {
            bars.addLast(peak)
            if (bars.size > KEPT) bars.removeFirst()
            peak = loudnessOf(level)
            begun += SLOT_MS
        }
        start = begun
        return (now - begun).toFloat() / SLOT_MS
    }

    /** The [i]th newest bar's loudness, 0…1; 0 from before the recording. */
    fun loudness(i: Int): Float = bars.getOrElse(bars.size - 1 - i) { 0f }

    companion object {
        /** How long one bar stands for. */
        const val SLOT_MS = 100L
        /** More bars than any message box is wide. */
        private const val KEPT = 400

        /** How tall the microphone's [level] stands: a quiet room is a dot, a clear voice nearly the whole height. */
        fun loudnessOf(level: Float): Float = ((level - 0.2f) / 0.6f).coerceIn(0f, 1f).pow(1.5f)
    }
}
