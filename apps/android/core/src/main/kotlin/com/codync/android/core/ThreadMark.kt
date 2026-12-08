package com.codync.android.core

/**
 * The one mark at the end of a thread's row (iOS `ThreadMark`): for a thread the user started, its status mark
 * doubles as its notification; a thread a bot started has none, or with *Show bot threads' status* on (and on every host
 * before it) its plain status mark, with no seen or unseen state.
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

/** Whether its status shows in the Threads list: a thread the user started, or one a bot started while its computer shows bot
 *  threads' status ([botStatus]). A host before dots says nothing about who started it: it shows. */
fun WorkTask.statusShown(botStatus: Boolean): Boolean = origin != ThreadOrigin.Bot || botStatus

/** Its row's mark; null for nothing (done, and seen if the user started it; a bot's while its status doesn't show). A working thread
 *  keeps its spinner. */
fun WorkTask.threadMark(botStatus: Boolean): ThreadMark? = if (statusShown(botStatus)) shownMark else null

private val WorkTask.shownMark: ThreadMark? get() {
    if (status == WorkStatus.Working) return ThreadMark.Status(WorkStatus.Working)
    dot?.let { return ThreadMark.Dot(it) }
    val failed = status == WorkStatus.Failed || status == WorkStatus.Stopped
    if (origin == ThreadOrigin.User && failed) return ThreadMark.SeenFailure(status)
    return if (status == WorkStatus.Done) null else ThreadMark.Status(status)
}

/** A Threads row's mark ([WorkTask.threadMark]). */
val <T> ThreadRow<T>.mark: ThreadMark? get() = task.threadMark(shown)

/** The Threads tab's dot: the highest of the threads the user started (the only ones with a dot) among [roster]'s bots. */
fun <T> threadsDot(roster: List<T>, bot: (T) -> Bot): NotificationDot? = roster.flatMap { bot(it).work }.highestDot { it.dot }

/** The highest dot of the threads the user started in a Threads group. */
val <T> ThreadGroup<T>.dot: NotificationDot? get() = rows.highestDot { it.task.dot }

/** A folded heading's mark and the row it comes from. */
data class FoldedMark<T>(val mark: ThreadMark, val from: ThreadRow<T>)

/** The status marks a folded heading takes from its rows, highest first (a row that needs the user with its status shown is under
 *  Needs you, never in a group). */
private val HEADING_STATUSES = listOf(
    WorkStatus.Failed to setOf(WorkStatus.Failed, WorkStatus.Stopped),
    WorkStatus.Working to setOf(WorkStatus.Working),
)

/** What a Threads group's heading shows while folded (iOS `Group.folded`, the desktop's `foldedGroupMark`): the highest dot of the
 *  threads the user started, else the highest status mark its rows show (failed or stopped, then working; a bot-started thread's
 *  only while shown). Never a failed thread's mark as a fallback: one nobody can clear would stay for good. */
val <T> ThreadGroup<T>.folded: FoldedMark<T>? get() = rows.foldedMark()

/** What a folded Plans heading shows: [folded] over the group's plans. */
val <T> ThreadGroup<T>.foldedPlans: FoldedMark<T>? get() = plans.foldedMark()

private fun <T> List<ThreadRow<T>>.foldedMark(): FoldedMark<T>? {
    for (dot in listOf(NotificationDot.NeedsYou, NotificationDot.Failed, NotificationDot.Unread)) {
        firstOrNull { it.task.dot == dot }?.let { return FoldedMark(ThreadMark.Dot(dot), it) }
    }
    for ((shown, matching) in HEADING_STATUSES) {
        firstOrNull { (it.mark as? ThreadMark.Status)?.status in matching }?.let { return FoldedMark(ThreadMark.Status(shown), it) }
    }
    return null
}
