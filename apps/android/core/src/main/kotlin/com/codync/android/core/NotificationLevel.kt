package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * How much a computer, or one bot, notifies (the host's `NotificationLevel`, plus [Off], which a phone says by
 * unregistering). [detail] describes it in a menu, [summary] under a computer's row.
 */
@Serializable
enum class NotificationLevel(val wire: String, val title: String, val detail: String, val summary: String = detail) {
    @SerialName("off") Off("off", "Off", "Nothing from this computer"),
    @SerialName("all") All("all", "All", "Every reply and report"),
    @SerialName("important") Important("important", "Important", "Results you're waiting for, and what needs you",
        "Results you're waiting for and what needs you make a sound. The rest arrives silently."),
    @SerialName("needed") Needed("needed", "Only when needed", "Only questions, approvals and errors",
        "Only questions, approvals and errors make a sound. The rest arrives silently.");

    /** Whether an on/off switch can say it: the row a computer without levels gets. */
    val fitsSwitch: Boolean get() = this == Off || this == All
}
