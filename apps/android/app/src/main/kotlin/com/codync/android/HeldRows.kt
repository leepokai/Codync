package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue

/**
 * The rows of a list that a finger is about to pick from, kept in their places (iOS `HeldRows`): while the list is open, what
 * only moves a row (a new message, another status) shows at its next opening, or the finger lands on the row that slid
 * under it. [place] puts the rows as they are now where they were held.
 */
internal class HeldRows<Rows : Any>(private val place: (now: Rows, held: Rows) -> Rows) {
    private var held: Rows? = null
    private var arrangement: Any? = null

    /**
     * [now] in the places it was held in. [arrangement]: which rows there are and how the user has them laid out; when that changes
     * they are held as they stand now, and so are the first ones after [release].
     */
    fun inPlace(now: Rows, arrangement: Any): Rows {
        val standing = held
        if (standing != null && arrangement == this.arrangement) return place(now, standing)
        held = now
        this.arrangement = arrangement
        return now
    }

    /** From here on they stand where they are at the moment. */
    fun release() {
        held = null
        arrangement = null
    }
}

/** How long nobody touches a list that stays on the screen before it catches up with what came and moved meanwhile. */
private const val REST_MILLIS = 10_000L

/** Goes up each time a list has rested that long while it [isShown]: part of its arrangement, so its rows are held anew (iOS `catchesUp`). */
@Composable internal fun rests(isShown: Boolean): Int {
    var rests by remember { mutableIntStateOf(0) }
    LaunchedEffect(isShown) {
        if (isShown) while (true) {
            AppTouches.awaitIdle(REST_MILLIS)
            rests++
        }
    }
    return rests
}

/** The rows of [held], each as it is now; [key] tells them apart. */
internal fun <Row : Any> List<Row>.standingAs(held: List<Row>, key: (Row) -> Any): List<Row> {
    val now = associateBy(key)
    return held.map { now[key(it)] ?: it }
}
