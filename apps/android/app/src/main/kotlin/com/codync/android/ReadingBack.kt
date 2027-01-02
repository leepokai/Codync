package com.codync.android

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.codync.android.design.*

/** More than a finger that wavers. */
private const val TURN_DP = 26f
private const val AWAY_FROM_END_DP = 90f

/**
 * Whether the reader goes back through a conversation, for the row of tabs at its end to give way (iOS `ReadingBack`): once they have moved it
 * more than a little up, well away from its end, until as much down again, or until it [stop]s.
 */
internal class ReadingBack {
    var isOn by mutableStateOf(false)
        private set
    /** How far the reader has gone since they last turned around; up is less than nothing. */
    private var gone = 0f

    /** The reader moved the conversation [by], up less than nothing, to where [left] of it is still under the page's end; both in dp. */
    fun move(by: Float, left: Float) {
        if (by * gone < 0) gone = 0f
        gone += by
        if (gone < -TURN_DP && left > AWAY_FROM_END_DP) isOn = true
        else if (gone > TURN_DP) isOn = false
    }

    fun stop() {
        isOn = false
        gone = 0f
    }
}

/**
 * Comes down to the place of the row of tabs while that is away for a conversation read back ([reading]; iOS `comesDown`). What is measured
 * stays, so the conversation's end does too, and nothing moves under the reader's finger.
 */
@Composable internal fun Modifier.comesDown(reading: ReadingBack?): Modifier {
    val down by animateDpAsState(if (reading?.isOn == true) TAB_ROW_HEIGHT else 0.dp, Motion.layout(), label = "Comes down")
    return offset { IntOffset(0, down.roundToPx()) }
}
