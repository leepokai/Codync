package com.codync.android.core

import kotlinx.serialization.Serializable

/** A limit as the user set it (`limits.<key>`, `sessionWakes`): on or off, and the number it holds to. */
@Serializable
data class Limit(val on: Boolean = false, val at: Int = 0)

/** How a limit's number reads: a usage percent, a count, minutes, or a count per hour. */
enum class LimitUnit { Percent, Count, Minutes, PerHour }

/**
 * One limit the settings show (docs/features/usage-limits.md#usage-brakes): its wire key, its scale (`min..max` in
 * steps of [step], [default] until the user moves it; the host's `LimitKey::scale`) and its words (iOS `Limit.Key`).
 */
data class LimitSpec(val key: String, val title: String, val detail: String, val unit: LimitUnit,
    val min: Int, val max: Int, val step: Int, val default: Int) {
    /** The stepper's label. */
    val label: String get() = when (unit) {
        LimitUnit.Percent -> "Starts at"
        LimitUnit.Count -> "At most"
        LimitUnit.Minutes -> "Every"
        LimitUnit.PerHour -> "Per hour"
    }
}

/** A bot's limits shown under Near usage limit, after Slow down and Pause bot-to-bot work. */
val NEAR_LIMIT_LIMITS = listOf(
    LimitSpec("backgroundNearLimit", "Hold background work near usage limit",
        "Near the agent's usage limit, dreaming, the lead's scheduled check-ins and watchdog wake-ups wait. Off: they run at any usage.",
        LimitUnit.Percent, 50, 95, 5, 75),
)

/** A bot's limits on work that goes on without the user. */
val WORK_LIMITS = listOf(
    LimitSpec("waitingRequests", "Limit waiting requests to bots", "Refuse the bot's requests to other bots while this many wait to start.",
        LimitUnit.Count, 4, 100, 4, 16),
    LimitSpec("waitingTasks", "Limit waiting tasks", "The bot can't add more tasks to its box while this many wait to start.",
        LimitUnit.Count, 5, 100, 5, 20),
    LimitSpec("conversationRounds", "Limit conversation rounds",
        "How many times bots and threads, here or on other computers, can pass messages on in a row before one more to this bot stops.",
        LimitUnit.Count, 2, 50, 2, 8),
    LimitSpec("followUpChain", "Limit follow-ups in a row",
        "After this many follow-ups in a row without a word from you, the bot stops and asks you.", LimitUnit.Count, 4, 100, 4, 24),
    LimitSpec("waitingFollowUps", "Limit waiting follow-ups", "The bot can't set more follow-ups while this many wait.",
        LimitUnit.Count, 2, 50, 2, 10),
    LimitSpec("routineQueue", "Limit queued routine runs",
        "A routine of this bot's refuses new runs while this many wait to start; a webhook tries again later.", LimitUnit.Count, 4, 100, 4, 16),
    LimitSpec("createdBots", "Limit bots it creates",
        "With Manage team on, the bot can't create more bots while this many made by it or by its bots are still there.", LimitUnit.Count, 5, 50, 5, 20),
    LimitSpec("createdRoutines", "Limit routines per change",
        "With Manage team on, one change by the bot saves at most this many routines.", LimitUnit.Count, 5, 50, 5, 20),
    LimitSpec("watchdogWakes", "Space out watchdog wake-ups",
        "Wake the bot for one stuck thread at most once in this long. Off: as often as the watchdog looks, every 5 minutes.",
        LimitUnit.Minutes, 15, 240, 15, 60),
)

/** A group's limits on its room turns. */
val GROUP_LIMITS = listOf(
    LimitSpec("groupRounds", "Limit rounds",
        "A room turn stops after this many rounds of members answering each other. Off: it goes on until no one is asked.",
        LimitUnit.Count, 1, 10, 1, 3),
    LimitSpec("groupReplies", "Limit replies", "A room turn stops after this many replies in all.", LimitUnit.Count, 2, 50, 2, 10),
)

/** The computer's limit on a coding agent session's wakes by push (`sessionWakes`, `setSessionWakes`). */
val SESSION_WAKES = LimitSpec("sessionWakes", "Limit session wake-ups",
    "A coding agent session on this computer is woken by new letters at most this many times an hour. Off: every letter can wake it.",
    LimitUnit.PerHour, 2, 60, 2, 12)

/**
 * [mine] with each limit it didn't change from [base] taken from [fresh]: a limit changed elsewhere is kept. One that differs
 * in [sent] (a save on the way) was changed here too, even when it's back at [base] by now.
 */
fun rebasedLimits(mine: Map<String, Limit>?, base: Map<String, Limit>?, fresh: Map<String, Limit>?, sent: Map<String, Limit>?): Map<String, Limit>? {
    if (mine == null || fresh == null) return fresh ?: mine
    return fresh + mine.filter { (key, limit) -> base?.get(key) != limit || sent?.get(key) != limit }
}
