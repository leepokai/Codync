package com.codync.android

import com.codync.android.core.StatusGroup

/**
 * The status group each bot stands in while its list is open, kept with its row's place ([HeldRows], iOS `HeldStatuses`): a
 * heading counts the rows under it and a move goes among them, whatever a bot's status became meanwhile.
 */
internal class HeldStatuses {
    private val groups = mutableMapOf<String, StatusGroup>()

    /** While on, a bot stands in the group it was first asked for in. */
    var holds = false
        set(value) {
            if (!value) groups.clear()
            field = value
        }

    /** The group of the bot [key], whose status puts it in [now]. */
    fun group(key: String, now: StatusGroup): StatusGroup = if (holds) groups.getOrPut(key) { now } else now
}
