package com.codync.android

import com.codync.android.core.MERGED
import com.codync.android.core.ThreadGroup
import com.codync.android.core.ThreadGroupKind
import com.codync.android.core.ThreadRow
import com.codync.android.core.ThreadSections

/**
 * The bots of the computers the roster shows ([shown], in its order), each computer's in the order its roster shows them
 * (pinned, then section by section as [sectionOrder] has that computer's), a folded section's or computer's included; then
 * each of those computers' box of threads started without a bot, which the roster hides. Each bot's `work` holds its
 * computer's older threads it doesn't ([withOlder]), so the list and its search treat them as its own.
 */
internal fun threadRoster(shown: List<AppState>, merged: List<String>?, sectionOrder: (String) -> List<String>): List<WorkingBot> =
    rosterBots(shown, merged, sectionOrder) +
        shown.mapNotNull { state -> state.bots.firstOrNull { it.plain && !it.deleted }?.let { WorkingBot(state, state.withOlder(it)) } }

/** Each computer's bots as its roster shows them; with Group by computer off ([merged]: the saved interleaving), the one merged list's. */
private fun rosterBots(shown: List<AppState>, merged: List<String>?, sectionOrder: (String) -> List<String>): List<WorkingBot> {
    if (merged == null || shown.size < 2) return shown.flatMap { state ->
        shownBots(roster(state.bots), sectionOrder(state.computer.id)).map { WorkingBot(state, state.withOlder(it)) }
    }
    val all = MergedList(shown, merged)
    val states = shown.associateBy { it.computer.id }
    return shownBots(all.bots, sectionOrder(MERGED)).mapNotNull { bot ->
        all.owner(bot)?.let { states[it.computerId] }?.let { WorkingBot(it, it.withOlder(bot)) }
    }
}

/** One line of the thread list. A thread's [key] is of the part it stands in: one that moves to another comes anew there (iOS `ThreadList.rows`). */
internal sealed interface ThreadListLine {
    val key: String

    /** What stands over a part of the list; [count]: how many threads it has, grouped by status. */
    data class Label(val title: String, val count: Int? = null) : ThreadListLine { override val key: String get() = "label/$title" }

    data class Group(val group: ThreadGroup<WorkingBot>, val folded: Boolean) : ThreadListLine { override val key: String get() = "group/${group.key}" }

    /** The heading of [group]'s plans. */
    data class Plans(val group: ThreadGroup<WorkingBot>, val folded: Boolean) : ThreadListLine { override val key: String get() = "plans/${group.key}" }

    /** A thread in [part]; [under]: the kind of group whose heading it stands under, if any. */
    data class Row(val part: String, val row: ThreadRow<WorkingBot>, val under: ThreadGroupKind? = null) : ThreadListLine {
        override val key: String get() = "row/$part/${row.id}"
    }

    /** Sets a group's other threads apart from the plans over them. */
    data class Gap(val group: String) : ThreadListLine { override val key: String get() = "gap/$group" }

    /** Leads to the rest of Recent. */
    data object More : ThreadListLine { override val key: String get() = "more" }
}

/** The rows of Recent shown before "Show more" (desktop `SHOWN_RECENT`). */
internal const val SHOWN_RECENT = 8

/**
 * The thread list as it shows: what needs the user; the status groups, each under its count, as is Needs you then ([counted]); the other
 * groups, those of a kind together, without the rows of the [folded] ones; and what is left, the newest of it or with [showsAll] all.
 */
internal fun threadListLines(sections: ThreadSections<WorkingBot>, folded: Set<String>, counted: Boolean, showsAll: Boolean): List<ThreadListLine> = buildList {
    if (sections.needsYou.isNotEmpty()) add(ThreadListLine.Label("Needs you", sections.needsYou.size.takeIf { counted }))
    sections.needsYou.mapTo(this) { ThreadListLine.Row("needs", it) }
    for ((status, rows) in sections.byStatus) {
        add(ThreadListLine.Label(status.title(bots = false), rows.size))
        rows.mapTo(this) { ThreadListLine.Row("status/$status", it) }
    }
    for ((kind, groups) in sections.groups.groupBy { it.kind }.toSortedMap()) {
        add(ThreadListLine.Label(kind.title))
        groups.flatMapTo(this) { groupLines(it, folded) }
    }
    if (sections.recent.isEmpty()) return@buildList
    add(ThreadListLine.Label("Recent"))
    val recent = if (showsAll) sections.recent else sections.recent.take(SHOWN_RECENT)
    recent.mapTo(this) { ThreadListLine.Row("recent", it) }
    if (recent.size < sections.recent.size) add(ThreadListLine.More)
}

/** [group]'s heading and, unless it is among the [folded], its plans under a heading that folds too, then its other threads. */
private fun groupLines(group: ThreadGroup<WorkingBot>, folded: Set<String>): List<ThreadListLine> = buildList {
    val isFolded = group.key in folded
    add(ThreadListLine.Group(group, isFolded))
    if (isFolded) return@buildList
    val plans = group.plans
    val threads = group.threads
    if (plans.isNotEmpty()) {
        val plansFolded = group.plansKey in folded
        add(ThreadListLine.Plans(group, plansFolded))
        if (!plansFolded) plans.mapTo(this) { ThreadListLine.Row("${group.key}/plans", it, group.kind) }
        if (threads.isNotEmpty()) add(ThreadListLine.Gap(group.key))
    }
    threads.mapTo(this) { ThreadListLine.Row(group.key, it, group.kind) }
}

private val ThreadGroupKind.title: String get() = when (this) {
    ThreadGroupKind.Folder -> "Folders"
    ThreadGroupKind.Routine -> "Routines"
    ThreadGroupKind.Bot -> "Bots"
    ThreadGroupKind.Computer -> "Computers"
}
