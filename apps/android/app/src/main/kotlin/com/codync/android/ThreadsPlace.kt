package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.BotOn
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.NotificationDot
import com.codync.android.core.ThreadReference
import com.codync.android.core.WorkTask
import com.codync.android.core.highestDot
import kotlinx.serialization.Serializable

// What the Threads tab shows: the thread opened last, or a new one in its place (iOS `AccountStore+Threads`).

/** What the next launch opens the tab with. */
@Serializable internal data class KeptThreads(val last: ThreadReference? = null, val starts: Boolean = false, val picked: NewThreadChoice? = null) {
    val place: ThreadsPlace get() = ThreadsPlace(last, starts, picked = picked)
}

/**
 * The thread opened [last], or with [starts] a new one in its place. [task]: the last one as it was when it came here, null until its
 * computer has sent it. [over]: the tasks whose threads its plan's links opened over it. [opening] counts the links that found their
 * thread here already: each starts its page anew, without the sheets over it ([ShownChat.opening]). [picked]: who the new one is with,
 * where it works and what it runs on, once something was picked or typed for it.
 */
data class ThreadsPlace(val last: ThreadReference? = null, val starts: Boolean = false, val task: WorkTask? = null, val over: List<String> = emptyList(),
    val opening: Int = 0, val picked: NewThreadChoice? = null) {
    /** The thread the tab shows or waits for; null while a new one stands in it. */
    internal val shown: ThreadReference? get() = last.takeUnless { starts }
    /** The thread it waits for. */
    internal val awaited: ThreadReference? get() = shown.takeIf { task == null }
    internal val kept: KeptThreads get() = KeptThreads(last, starts, picked)

    /** [thread] takes the tab, as [task] once this phone has that. */
    internal fun showing(thread: ThreadReference, task: WorkTask?): ThreadsPlace =
        copy(last = if (task == null) thread else thread.copy(name = ThreadReference.Name.Task(task.id)), starts = false, task = task, over = emptyList())

    /** [showing], as a link or a notification asks. */
    internal fun showingByLink(thread: ThreadReference, task: WorkTask?): ThreadsPlace =
        showing(thread, task).let { if (it.last == shown) it.copy(opening = opening + 1) else it }

    /** One that was left without [words] starts over, as the last thread sent. */
    internal fun starting(words: Boolean): ThreadsPlace = copy(starts = true, over = emptyList(), picked = picked.takeIf { starts || words })

    /** Another tab came to the front: a new thread left without [words] gives its place back to the last one. */
    internal fun left(words: Boolean): ThreadsPlace = if (words) this else copy(starts = false)

    /** As the next launch opens it, with what [states] have by then. */
    internal fun reopened(states: List<AppState>): ThreadsPlace =
        (last?.let { showing(it, states.held(it)).copy(starts = starts) } ?: this).left(states.haveNewWords())

    /** The new thread in it became [began]: left meanwhile, the tab comes back to that. */
    internal fun taking(began: ThreadReference): ThreadsPlace =
        if (shown == null) copy(last = began, starts = true, task = null, picked = null) else copy(picked = null)

    /** The threads [gone] speaks of aren't there any more: a new one takes the last one's place, and one opened over it closes. */
    internal fun without(gone: (ThreadReference) -> Boolean): ThreadsPlace = when {
        last == null -> this
        gone(last) -> copy(last = null, task = null, over = emptyList())
        else -> copy(over = over.takeWhile { !gone(last.copy(name = ThreadReference.Name.Task(it))) })
    }

    /** What stands in the tab, as far as [states] have it. */
    internal fun page(states: List<AppState>): ThreadsPage {
        val thread = shown ?: return ThreadsPage.New
        val of = states.holder(thread) ?: return if (task != null && states.hasLost(thread)) ThreadsPage.New else ThreadsPage.Awaited
        return ThreadsPage.Thread(of, of.bot.work.firstOrNull(thread::names) ?: task ?: return ThreadsPage.Awaited)
    }

    /** The highest dot of the threads in [roster] that the tab doesn't show. */
    internal fun others(roster: List<WorkingBot>): NotificationDot? =
        roster.flatMap { of -> of.bot.work.filterNot { of.isIn(shown, it) } }.highestDot { it.dot }
}

/** A page of the Threads tab. */
internal sealed interface ThreadsPage {
    data object New : ThreadsPage
    /** Its computer hasn't sent the thread yet. */
    data object Awaited : ThreadsPage
    class Thread(val of: WorkingBot, val task: WorkTask) : ThreadsPage
}

/** A bot with its computer's state, its `work` with the older threads the phone holds of it. */
internal class WorkingBot(val state: AppState, val bot: Bot) {
    val on: BotOn get() = BotOn(state.computer.id, bot.id)

    fun thread(task: WorkTask) = ThreadReference(state.computer.id, bot.id, ThreadReference.Name.Task(task.id))

    /** Whether its [task] is the one [thread] names. */
    fun isIn(thread: ThreadReference?, task: WorkTask): Boolean =
        thread != null && thread.computerId == state.computer.id && thread.botId == bot.id && thread.names(task)
}

/** The bot [thread] is of, while its computer has it. */
internal fun List<AppState>.holder(thread: ThreadReference): WorkingBot? = firstOrNull { it.computer.id == thread.computerId }?.let { state ->
    state.bots.firstOrNull { it.id == thread.botId && !it.deleted }?.let { WorkingBot(state, state.withOlder(it)) }
}

/** [thread]'s task, once this phone has it. */
internal fun List<AppState>.held(thread: ThreadReference): WorkTask? =
    firstOrNull { it.computer.id == thread.computerId }?.heldTask(thread.botId, thread::names)

/** [thread]'s computer has said all it has. One that isn't here says nothing: an account opens and closes with its computers one by one. */
internal fun List<AppState>.listed(thread: ThreadReference): Boolean = any { it.computer.id == thread.computerId && it.rosterIsCurrent }

/** The bot of [thread] is gone, as its computer has said. */
internal fun List<AppState>.hasLost(thread: ThreadReference): Boolean = listed(thread) && holder(thread) == null

/** What changes the answer to where [thread] is: this phone has it, or its computer has said all it has. */
internal data class Whereabouts(val thread: ThreadReference, val held: Boolean, val listed: Boolean)

internal fun List<AppState>.whereabouts(thread: ThreadReference) = Whereabouts(thread, held(thread) != null, listed(thread))

/** Words wait in a new thread on one of these computers. */
internal fun List<AppState>.haveNewWords(): Boolean = any { !it.drafts[NEW_THREAD_DRAFT]?.text.isNullOrBlank() }

/** What a thread can start with isn't known yet: a computer that may still answer hasn't said what it does, or sends its bots for the first time. */
internal fun List<AppState>.waitForStarts(): Boolean = any { it.awaitsBots || it.answers && it.hello == null }
