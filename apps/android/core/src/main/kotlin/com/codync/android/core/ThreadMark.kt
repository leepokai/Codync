package com.codync.android.core

/**
 * The one mark at the end of a thread's row (iOS `ThreadMark`): for a thread the user started, its status mark
 * doubles as its notification; a thread a bot started (and every thread from a host before dots) has its plain
 * status mark, with no seen or unseen state.
 */
sealed interface ThreadMark {
    /** Unseen, a thread the user started: amber until answered, white for a new reply or done, coral once it failed or was stopped. */
    data class Dot(val dot: NotificationDot) : ThreadMark
    /** A thread the user started that failed or was stopped ([status]: how it ended) and has been seen: the coral mark, dimmed. */
    data class SeenFailure(val status: WorkStatus) : ThreadMark
    /** The plain mark: working, waiting, needs you, or failed and stopped (coral, never dimmed). */
    data class Status(val status: WorkStatus) : ThreadMark

    /** What UI tests find a row by. */
    val accessibilityId: String get() = when (this) {
        is Dot -> dot.accessibilityId
        is SeenFailure -> "mark-failed-seen"
        is Status -> if (status == WorkStatus.Failed || status == WorkStatus.Stopped) "mark-failed" else "mark-${status.name.replaceFirstChar { it.lowercase() }}"
    }
}

/** Its row's mark; null for nothing (done, and seen if the user started it). A working thread keeps its spinner. */
val WorkTask.threadMark: ThreadMark? get() {
    if (status == WorkStatus.Working) return ThreadMark.Status(WorkStatus.Working)
    dot?.let { return ThreadMark.Dot(it) }
    val failed = status == WorkStatus.Failed || status == WorkStatus.Stopped
    if (origin == ThreadOrigin.User && failed) return ThreadMark.SeenFailure(status)
    return if (status == WorkStatus.Done) null else ThreadMark.Status(status)
}

/** The Threads tab's dot: the highest of the threads the user started (the only ones with a dot) among [roster]'s bots. */
fun <T> threadsDot(roster: List<T>, bot: (T) -> Bot): NotificationDot? = roster.flatMap { bot(it).work }.highestDot { it.dot }

/** The highest dot of the threads the user started in a Threads group. */
val <T> ThreadGroup<T>.dot: NotificationDot? get() = rows.highestDot { it.task.dot }

/** What a Threads group's heading shows while folded (iOS `foldedMark`, the desktop's `foldedGroupMark`): its highest
 *  dot, else what went wrong in it (its first failed thread's mark), else that something in it works. */
val <T> ThreadGroup<T>.foldedMark: ThreadMark? get() {
    dot?.let { return ThreadMark.Dot(it) }
    rows.firstOrNull { it.task.status == WorkStatus.Failed }?.let { return it.task.threadMark }
    return if (rows.any { it.task.status == WorkStatus.Working }) ThreadMark.Status(WorkStatus.Working) else null
}
