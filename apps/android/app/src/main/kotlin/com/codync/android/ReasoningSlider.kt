package com.codync.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import com.codync.android.core.ModelOption
import com.codync.android.design.*
import kotlin.math.roundToInt

/**
 * The model's effort, with stops from the harness (iOS `ReasoningSlider`): its name and a menu of the levels (Default
 * first: no override, the agent's own level) over a stepped track. Left at Default, the knob rests on the agent's own
 * level (else the middle one) with the track unfilled.
 */
@Composable internal fun ReasoningSlider(option: ModelOption, value: String?, choose: (String?) -> Unit) {
    val chosen = option.level(value)
    val last = (option.values.size - 1).coerceAtLeast(1)
    val index = option.restingLevel(value)
    val defaultName = tr("Default") + (option.defaultLevel?.let { " · " + tr(option.values[it].name) } ?: "")
    val name = chosen?.let { tr(option.values[it].name) } ?: defaultName
    val chooseCurrent by rememberUpdatedState(choose)
    val position by animateFloatAsState(index.toFloat() / last, Motion.hover(), label = "Reasoning position")
    val track = Palette.background
    val ink = Palette.text
    val dots = Palette.secondary
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        SettingLine(option.name) {
            ChoicePicker<String?>(chosen?.let { option.values[it].id }, listOf<Pair<String?, String>>(null to defaultName) +
                option.values.map { it.id to it.name }, choose, label = option.name)
        }
        if (option.values.size > 1) Canvas(Modifier.fillMaxWidth().height(36.dp)
            .semantics {
                contentDescription = option.name
                stateDescription = name
                progressBarRangeInfo = ProgressBarRangeInfo(index.toFloat(), 0f..last.toFloat(), (last - 1).coerceAtLeast(0))
                setProgress { progress ->
                    option.values.getOrNull(progress.roundToInt().coerceIn(0, last))?.let { chooseCurrent(it.id) }
                    true
                }
            }
            .pointerInput(option.id, option.values) {
                fun pick(x: Float) {
                    val edge = 18.dp.toPx()
                    val travel = (size.width - edge * 2).coerceAtLeast(1f)
                    val stop = (((x - edge) / travel).coerceIn(0f, 1f) * last).roundToInt()
                    option.values.getOrNull(stop)?.let { chooseCurrent(it.id) }
                }
                awaitEachGesture {
                    val down = awaitFirstDown()
                    pick(down.position.x)
                    drag(down.id) { change -> pick(change.position.x); change.consume() }
                }
            }) {
            val edge = 18.dp.toPx()
            val travel = (size.width - edge * 2).coerceAtLeast(0f)
            val center = size.height / 2
            val thumbX = edge + position * travel
            drawRoundRect(track, cornerRadius = CornerRadius(edge))
            if (chosen != null) clipPath(Path().apply { addRoundRect(RoundRect(0f, 0f, thumbX + edge, size.height, edge, edge)) }) {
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
            drawCircle(if (chosen != null) ink else dots, 15.dp.toPx(), Offset(thumbX, center))
        }
    }
}
