package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * How much of its plan the account a thread runs on has used, in the window its header ring shows (`work[].plan`, iOS
 * `PlanRing`). The host picks the window (`usage::ring`): the week, unless another window that holds the thread back is
 * past the host's fixed 75% (`HEADROOM_PERCENT`) and fuller, which is what stops the thread first.
 */
@Serializable data class PlanRing(
    /** The window's id (`seven_day`, `five_hour`…). */
    val id: String,
    /** Its name as the Usage tab shows it ("Weekly"). */
    val label: String,
    /** Whole percent used, 0 to 100. */
    val percent: Int,
    val level: Level,
    val resetsAt: Long? = null,
    /** The agent's checks fail since this reading: the Usage tab's "Out of date". */
    val outOfDate: Boolean = false,
) {
    /** How close the window is to its limit, which the ring's color follows: ink, amber, coral. */
    @Serializable enum class Level {
        @SerialName("low") Low,
        @SerialName("near") Near,
        @SerialName("exhausted") Exhausted;

        companion object {
            /** The host's fixed `HEADROOM_PERCENT`, where background work waits. */
            const val HEADROOM = 75.0

            /** A plan window's level by how much of it is used, as the host says the ring's. */
            fun of(percent: Double): Level = when {
                percent >= 100 -> Exhausted
                percent > HEADROOM -> Near
                else -> Low
            }
        }
    }

    /** Whole percent remaining, 0 to 100 (wire `percent` stays used%). */
    val remainingPercent: Int get() = (100 - percent.coerceIn(0, 100))

    /** What it says out loud: "Weekly · 58% left", the window named as the Usage tab names it ("Session" for the 5-hour one). */
    fun line(tr: (String) -> String): String =
        "${tr(windowTitle(label))} · ${fill(tr("{percent}% left"), "percent" to remainingPercent.toString())}"
}
