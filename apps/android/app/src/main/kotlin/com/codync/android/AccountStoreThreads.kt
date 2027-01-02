package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.ThreadReference
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

// The Threads tab's place in the account: the thread it opens with, or a new one ([ThreadsPlace], iOS `AccountStore+Threads`).

/** How long a new thread may wait to run before the tab shows it all the same (iOS `begin`). */
private const val THREAD_START_MILLIS = 10_000L

private fun AccountStore.computers(): List<AppState> = stores.value.map { it.state.value }

private fun MutableStateFlow<AccountContext>.changeThreads(change: (ThreadsPlace) -> ThreadsPlace) = update { it.copy(threads = change(it.threads)) }

/** [thread], picked in the thread list, takes the Threads tab: shown at once where this phone has it, else once its computer sends it. */
internal fun AccountStore.show(thread: ThreadReference) {
    val task = computers().held(thread)
    mutableState.changeThreads { it.showing(thread, task) }
}

/** [show], as a link or a notification asks. */
internal fun AccountStore.showByLink(thread: ThreadReference) {
    val task = computers().held(thread)
    mutableState.changeThreads { it.showingByLink(thread, task) }
}

/** A new thread takes the Threads tab. */
internal fun AccountStore.startThread() {
    val words = computers().haveNewWords()
    mutableState.changeThreads { it.starting(words) }
}

/** Something was picked or typed for the new thread, which is as [choice] has it from then on. */
internal fun AccountStore.pickNewThread(choice: NewThreadChoice) = mutableState.changeThreads { it.copy(picked = choice) }

/** Another tab came to the front. */
internal fun AccountStore.leaveThreads() {
    val words = computers().haveNewWords()
    mutableState.changeThreads { it.left(words) }
}

/** The threads [gone] speaks of aren't there any more. */
internal fun AccountStore.closeThread(gone: (ThreadReference) -> Boolean) = mutableState.changeThreads { it.without(gone) }

/** The thread shown closes once its bot is gone, as far as its computer has said. */
internal fun AccountStore.leaveLostThread() {
    val computers = computers()
    closeThread(computers::hasLost)
}

/** The tab opens with what the launch before showed, as far as this phone has it. */
internal fun AccountStore.reopenThread() {
    val computers = computers()
    // Of a computer that was forgotten as the app closed.
    closeThread { thread -> state.value.computers.none { it.id == thread.computerId } }
    mutableState.changeThreads { it.reopened(computers) }
}

/** Saves what the tab shows as that changes from [kept] on, for the next launch. */
internal fun AccountStore.keepThreads(kept: KeptThreads) {
    val local = local
    contextScope.launch(Dispatchers.IO) {
        state.map { it.threads.kept }.onStart { emit(kept) }.distinctUntilChanged().drop(1).collect { local.saveThreads(it) }
    }
}

/** Opens the thread of [bot]'s task [taskId], which a plan's link leads to, over the tab's and those over it; one of these is gone back to. */
internal fun AccountStore.openLinkedThread(bot: Bot, taskId: String) {
    val place = state.value.threads
    val own = place.last?.name as? ThreadReference.Name.Task ?: return
    val over = openPlanLink(bot, taskId, listOf(own.id) + place.over, taskId).drop(1)
    mutableState.changeThreads { it.copy(over = over) }
}

/** Closes the thread opened last over the tab's. */
internal fun AccountStore.closeLinkedThread() = mutableState.changeThreads { it.copy(over = it.over.dropLast(1)) }

/** Looks for the awaited thread among what its computer sent, then its older ones. */
internal suspend fun AccountStore.findThread() {
    try { mutableState.findThread(::computers) { store(it.computerId)?.findTask(it.botId, it::names) } }
    catch (cancelled: CancellationException) { throw cancelled }
    // Asked again with the next connection.
    catch (error: Exception) { android.util.Log.i("Codync", "Thread not found yet: ${error.message}") }
}

/** [AccountStore.findThread] for the thread this account waits for: [look] asks its computer. One that is gone makes way for a new thread. */
internal suspend fun MutableStateFlow<AccountContext>.findThread(computers: () -> List<AppState>, look: suspend (ThreadReference) -> Unit) {
    val wanted = value.threads.awaited ?: return
    if (computers().held(wanted) == null) {
        // Asked again once its bots are in.
        if (!computers().listed(wanted)) return
        look(wanted)
        if (value.threads.awaited != wanted) return
    }
    val task = computers().held(wanted)
    if (task != null) return changeThreads { it.showing(wanted, task) }
    Analytics.capture(AnalyticsEvent.ThreadGone(if (wanted.name is ThreadReference.Name.Task) AwaitedThread.Launch else AwaitedThread.Notification))
    changeThreads { place -> place.without { it == wanted } }
}

/**
 * Starts a thread on [text] as [choice] and [setup] have it, on [store]; the Threads tab shows it once it runs. Its words leave the box once
 * the computer has them, unless others stand there by then. A failure goes to [failed], where it was written.
 */
internal fun AccountStore.beginThread(store: AppStore, choice: NewThreadChoice, text: String, setup: JsonObject?, failed: (String) -> Unit) =
    store.action(startThreadKey(choice.botId)) {
        val began = try { store.startThread(choice.botId, text, setup) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { return@action failed(failure.message ?: "Couldn't complete the action.") }
        noteNewThread(choice.forNext)
        if (store.state.value.drafts[NEW_THREAD_DRAFT]?.text == text) store.editDraft(NEW_THREAD_DRAFT, "")
        mutableState.showOnceItRuns(began, store.state, THREAD_START_MILLIS)
    }

/** [began], just started on [computer], takes the tab once it runs, or after [most] as one that waits behind others; unless something else is in
 *  the tab by then. */
internal suspend fun MutableStateFlow<AccountContext>.showOnceItRuns(began: ThreadReference, computer: StateFlow<AppState>, most: Long) {
    changeThreads { it.taking(began) }
    computer.awaitThread(began, most)
    val task = listOf(computer.value).held(began)
    changeThreads { if (it.starts && it.last == began) it.showing(began, task) else it }
}
