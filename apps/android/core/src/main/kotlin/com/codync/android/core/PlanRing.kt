package com.codync.android.core

import kotlinx.serialization.Serializable

/**
 * How much of its plan the account a thread runs on has used, in the one window its ⋯ names (`work[].plan`, iOS `PlanRing`,
 * the ring in the desktop's header). The host picks the window (`usage::ring`): the week, unless another window that holds
 * the thread back is past the host's fixed 75% (`HEADROOM_PERCENT`) and fuller, which is what stops the thread first.
 */
@Serializable data class PlanRing(
    /** The window's name as the host has it ("Weekly", "5-hour"). */
    val label: String,
    /** Whole percent used, 0 to 100. */
    val percent: Int,
    /** The agent's checks fail since this reading: the Usage tab's "Out of date". */
    val outOfDate: Boolean = false,
) {
    /** How close a plan's window is to its limit, which its color follows: ink, amber, coral. */
    enum class Level {
        Low, Near, Exhausted;

        companion object {
            /** The host's fixed `HEADROOM_PERCENT`, where background work waits. */
            const val HEADROOM = 75.0

            /** A plan window's level by how much of it is used. */
            fun of(percent: Double): Level = when {
                percent >= 100 -> Exhausted
                percent > HEADROOM -> Near
                else -> Low
            }
        }
    }

    /** "Weekly · 42% used", the window named as the Usage tab names it ("Session" for the 5-hour one), then "Out of date"
     *  where it is. */
    fun line(tr: (String) -> String): String = listOfNotNull(tr(windowTitle(label)),
        fill(tr("{percent}% used"), "percent" to percent.coerceIn(0, 100).toString()), tr("Out of date").takeIf { outOfDate }).joinToString(" · ")
}
