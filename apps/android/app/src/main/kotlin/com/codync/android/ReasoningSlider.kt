package com.codync.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import com.codync.android.core.ModelOption
import com.codync.android.design.*
import kotlin.math.roundToInt

/**
 * The model's effort, with stops from the harness (iOS `ReasoningSlider`): its name and the level it runs at (the chosen
 * one, else the agent's own, else the middle one) over a stepped track. Landing on the agent's own level removes the
 * override, so the bot keeps following the agent.
 */
@Composable internal fun ReasoningSlider(option: ModelOption, value: String?, choose: (String?) -> Unit) {
    val last = (option.values.size - 1).coerceAtLeast(1)
    val index = option.restingLevel(value)
    val title = tr(option.name)
    val name = option.values.getOrNull(index)?.let { tr(it.name) }.orEmpty()
    val haptics = LocalHapticFeedback.current
    val pickCurrent by rememberUpdatedState { stop: Int ->
        if (stop in option.values.indices) {
            // A tick each time the knob reaches another level.
            if (stop != index) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
            // Against what is saved, not what shows: the middle level shown by default can be saved, and the agent's own
            // level clears a saved one the model no longer lists.
            option.selection(stop).let { if (it != value) choose(it) }
        }
    }
    val position by animateFloatAsState(index.toFloat() / last, Motion.hover(), label = "Reasoning position")
    val track = Palette.field
    val ink = Palette.text
    val dots = Palette.secondary
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        SettingLine(option.name) {
            Text(name, style = Type.subheadline, color = Palette.text)
        }
        if (option.values.size > 1) Canvas(Modifier.fillMaxWidth().height(36.dp)
            .semantics {
                testTagsAsResourceId = true
                contentDescription = title
                stateDescription = name
                progressBarRangeInfo = ProgressBarRangeInfo(index.toFloat(), 0f..last.toFloat(), (last - 1).coerceAtLeast(0))
                setProgress { progress ->
                    pickCurrent(progress.roundToInt().coerceIn(0, last))
                    true
                }
            }
            .testTag("effort-slider")
            // Nothing is picked on touch-down: a tap picks where it lands, and only a sideways drag moves the knob, so a
            // vertical swipe that starts on the track still scrolls the page or pulls the sheet down.
            .pointerInput(option.id, option.values) {
                fun pick(x: Float) {
                    val edge = 18.dp.toPx()
                    val travel = (size.width - edge * 2).coerceAtLeast(1f)
                    val stop = (((x - edge) / travel).coerceIn(0f, 1f) * last).roundToInt()
                    pickCurrent(stop)
                }
                awaitEachGesture {
                    val down = awaitFirstDown()
                    val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
                    if (drag != null) {
                        pick(drag.position.x)
                        horizontalDrag(drag.id) { change -> pick(change.position.x); change.consume() }
                    } else {
                        // A tap: lifted where it went down, not taken by a scroll.
                        currentEvent.changes.firstOrNull { it.id == down.id && it.changedToUp() }
                            ?.takeIf { (it.position - down.position).getDistance() < viewConfiguration.touchSlop }
                            ?.let { pick(it.position.x) }
                    }
                }
            }) {
            val edge = 18.dp.toPx()
            val travel = (size.width - edge * 2).coerceAtLeast(0f)
            val center = size.height / 2
            val thumbX = edge + position * travel
            drawRoundRect(track, cornerRadius = CornerRadius(edge))
            clipPath(Path().apply { addRoundRect(RoundRect(0f, 0f, thumbX + edge, size.height, edge, edge)) }) {
                val spacing = 6.dp.toPx()
                val columns = (size.width / spacing).toInt().coerceAtLeast(1)
                for (column in 0..columns) {
                    for (row in 0..5) {
                        drawCircle(ink.copy(alpha = .5f * column / columns), 1.dp.toPx(),
                            Offset(column * spacing, row * spacing + 3.dp.toPx()))
                    }
                }
            }
            option.values.indices.forEach { stop -> drawCircle(dots, 2.dp.toPx(), Offset(edge + stop.toFloat() / last * travel, center)) }
            drawCircle(ink, 15.dp.toPx(), Offset(thumbX, center))
        }
    }
}
