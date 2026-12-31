package com.codync.android

import com.codync.android.core.*
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// A thread's own transcript, read and written to from its chat ([ThreadChat]). Its entries never enter a chat
// (`AppState.entries`) nor the mirror: they are held per thread id while the thread is open.

/**
 * A thread's transcript opened: as the computer has it (newest 500), kept current from `threadEntry` events until
 * [closeThread].
 */
internal suspend fun AppStore.loadThread(botId: String, threadId: String) {
    // Held before the computer answers, so entries arriving meanwhile are kept and merged.
    mutableState.update { it.copy(threadEntries = it.threadEntries + (threadId to it.threadEntries[threadId].orEmpty())) }
    val entries = entriesOf(hostCall("threadEntries", body("botId" to botId, "threadId" to threadId), 20_000))
    mutableState.update { state ->
        val held = state.threadEntries[threadId] ?: return@update state
        state.copy(threadEntries = state.threadEntries + (threadId to mergeThreadEntries(held, entries)))
    }
}

/**
 * What [botId]'s task [taskId] was handed out with and what was said about it since; [opened] when its details have just
 * been opened. Throws what the computer said, and for an answer this app can't read.
 */
internal suspend fun AppStore.taskWords(botId: String, taskId: String, opened: Boolean): TaskWords {
    val request = buildJsonObject {
        put("botId", botId)
        put("taskId", taskId)
        put("opened", opened)
    }
    return TaskWords.decode(hostCall("taskWords", request, 20_000)) ?: throw IllegalStateException("Couldn't complete the action.")
}

/**
 * Plan thread [taskId]'s plan (`readPlan`): the latest, or [version], with every version listed. Throws what the computer
 * said ("no plan saved yet" before its first save, [isNoPlanYet]), and for an answer this app can't read.
 */
internal suspend fun AppStore.readPlan(botId: String, taskId: String, version: Int?): PlanText {
    val request = buildJsonObject {
        put("botId", botId)
        put("taskId", taskId)
        version?.let { put("version", it) }
    }
    return PlanText.decode(hostCall("readPlan", request, 20_000)) ?: throw IllegalStateException("Couldn't complete the action.")
}

/** Asks the computer to look a shown thread's pull request up again (it keeps to once a minute): it comes in the bot's
 *  `work[].pr` and in the answer, which an older thread (past `work`) shows. Null without an answer: offline, or a
 *  computer from before pull requests, which doesn't know the call. */
internal suspend fun AppStore.refreshThreadPr(botId: String, threadId: String): ShownPull? =
    try { shownPull(hostCall("refreshThreadPr", body("botId" to botId, "threadId" to threadId), 60_000)) }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { null }

/** One more thread chat holds [threadId]'s transcript (the same thread can show under its bot's details over it). */
internal fun AppStore.watchThread(threadId: String) = threadViews.open(threadId)

/** A thread chat of [threadId] closed: its transcript is let go once none holds it. */
internal fun AppStore.closeThread(threadId: String) {
    if (threadViews.close(threadId)) mutableState.update { it.copy(threadEntries = it.threadEntries - threadId) }
}

/** A thread chat of [threadId] came on screen: it is read while it stays, as a chat is, and its white or red dot goes
 *  on every device. */
internal fun AppStore.showThread(threadId: String) {
    if (threadViews.show(threadId)) acknowledgeVisible(listOf(threadId))
}

/** A thread chat of [threadId] left the screen (its tab hid, or it closed): what comes now stays unread. */
internal fun AppStore.hideThread(threadId: String) = threadViews.hide(threadId)

internal fun AppStore.receiveThreads(events: List<MirrorEvent>) = mutableState.update { state ->
    val received = state.threadEntries.receivingThreads(events)
    if (received === state.threadEntries) state else state.copy(threadEntries = received)
}

/**
 * The user writes [text] to the thread of [botId]'s task [taskId], with the files of its box's draft [draftKey], which
 * leaves the draft (none: words on one of its cards, no files). It shows at once (`AppState.threadSends`), and one the
 * computer refuses (a task that takes no message, one that ended too long ago) stays with why, to send again or drop.
 */
internal fun AppStore.sendToThread(botId: String, taskId: String, text: String, draftKey: String? = null) {
    val files = draftKey?.let { state.value.drafts[it]?.files }.orEmpty()
    if (text.isBlank() && files.isEmpty()) return
    val send = PendingSend(UUID.randomUUID().toString(), botId, text.trim(), System.currentTimeMillis(), files = files)
    lastSentNonce = send.nonce
    if (draftKey != null) {
        mutableState.update { it.copy(drafts = it.drafts - draftKey) }
        persistDrafts()
    }
    deliverToThread(taskId, send)
}

/** Sends [send] to [taskId]'s thread, again too: the same nonce, so the computer never takes it twice. */
internal fun AppStore.deliverToThread(taskId: String, send: PendingSend) {
    mutableState.update { it.holdingThreadSend(taskId, send.copy(status = SendStatus.Sending, error = null)) }
    contextScope.launch {
        try {
            val connection = ready()
            val ids = uploadFiles(connection, send, taskId)
            val reply = connection.call("send", send.body(ids, taskId), 30_000)
            val entry = Entry.decode(reply.jsonObject.getValue("entry").jsonObject)
            mutableState.update { it.withoutThreadSend(taskId, send.nonce).receivingThreadEntry(entry) }
            withContext(Dispatchers.IO) { send.files.forEach(attachments::discard) }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) {
            mutableState.update { it.holdingThreadSend(taskId, send.copy(status = SendStatus.Failed, error = error.message ?: "Couldn't send.")) }
        }
    }
}

/** A message to [taskId]'s thread that didn't go is dropped. */
internal fun AppStore.discardThreadSend(taskId: String, nonce: String) {
    val files = state.value.threadSends[taskId].orEmpty().firstOrNull { it.nonce == nonce }?.files.orEmpty()
    mutableState.update { it.withoutThreadSend(taskId, nonce) }
    if (files.isNotEmpty()) contextScope.launch(Dispatchers.IO) { files.forEach(attachments::discard) }
}

/** A message waiting in [taskId]'s thread goes now, as a chat's does ([steer]); the caller names the bot's task, never its thread. */
internal fun AppStore.steerThread(botId: String, taskId: String, entry: Entry) =
    command("steer", body("botId" to botId, "taskId" to taskId, "entryId" to entry.id), queuedKey(entry))

/** A message waiting in [taskId]'s thread never goes out: its row leaves when the computer says so (`removed`), its
 *  buttons waiting meanwhile. */
internal fun AppStore.unqueueThread(botId: String, taskId: String, entry: Entry) =
    command("unqueue", body("botId" to botId, "taskId" to taskId, "entryId" to entry.id), queuedKey(entry))

/** [send] among [taskId]'s messages on their way, in the place it had. */
internal fun AppState.holdingThreadSend(taskId: String, send: PendingSend): AppState {
    val held = threadSends[taskId].orEmpty()
    val next = if (held.any { it.nonce == send.nonce }) held.map { if (it.nonce == send.nonce) send else it } else held + send
    return copy(threadSends = threadSends + (taskId to next))
}

internal fun AppState.withoutThreadSend(taskId: String, nonce: String): AppState {
    val rest = threadSends[taskId].orEmpty().filterNot { it.nonce == nonce }
    return copy(threadSends = if (rest.isEmpty()) threadSends - taskId else threadSends + (taskId to rest))
}

/** A message to a thread as `send` answered it, in that thread's transcript (the entry's `botId`) when that is open: there before its event. */
internal fun AppState.receivingThreadEntry(entry: Entry): AppState {
    val held = threadEntries[entry.botId] ?: return this
    return copy(threadEntries = threadEntries + (entry.botId to mergeThreadEntries(held, listOf(entry))))
}

/**
 * Reads the computer's next page of older threads (`olderThreads`): the newest first, then the ones before the oldest held.
 * Nothing on a host without them, off the link, while a page loads or once none are left. A page that lands after the
 * list was dropped (a new hello, another Delete old threads), or fails after it, is let go and the first page asked again.
 */
internal fun AppStore.loadOlderThreads() {
    val now = state.value
    if (threadKeepDays(now.hello) == null || now.actualConnection !is LinkState.Ready) return
    val held = now.olderThreads
    if (held?.more == false) return
    val listed = !held?.shown.isNullOrEmpty()
    action("olderThreads") {
        val pages = mutableState.readOlderThreads(held?.before, now.olderThreadsGeneration) { before ->
            hostQuery("olderThreads", buildJsonObject { before?.let { put("before", it) } })
        }
        // The first page since launch onto a list that had none: the Threads list grows under the user.
        pages.firstOrNull()?.let { page ->
            ThreadListMove.older(!olderThreadsOpened, listed, page.threads.isNotEmpty())?.let { Analytics.capture(AnalyticsEvent.ThreadListMovedOnOpen(it)) }
            olderThreadsOpened = true
        }
    }
}

/**
 * [loadOlderThreads]'s pages from [from], asked under [asked], through [query] (the host's `olderThreads`); returns the
 * pages taken into the list.
 */
internal suspend fun MutableStateFlow<AppState>.readOlderThreads(from: Long?, asked: Int, query: suspend (before: Long?) -> JsonElement): List<OlderThreads> {
    var before = from
    var generation = asked
    val taken = mutableListOf<OlderThreads>()
    while (true) {
        val reply = try { query(before) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { if (value.droppedOlderThreadsSince(generation)) null else throw error }
        val page = reply?.let { OlderThreads.decode(it.jsonObject) }
        val next = page?.let { updateAndGet { it.takingOlderThreads(generation, page) } } ?: value
        if (page != null && !next.droppedOlderThreadsSince(generation)) taken += page
        // Dropped meanwhile (a new hello, another Delete old threads): the first page is asked again.
        if (!next.droppedOlderThreadsSince(generation) || threadKeepDays(next.hello) == null) return taken
        before = null
        generation = next.olderThreadsGeneration
    }
}

/** Opens [taskId]'s thread of [bot] from a row of its chat ([open], once this phone holds it); one that is gone says so. */
internal fun AppStore.openThread(bot: Bot, taskId: String, open: () -> Unit) {
    val names = { task: WorkTask -> task.id == taskId }
    if (state.value.heldTask(bot.id, names) != null) return open()
    action("openThread") {
        if (findTask(bot.id, names) != null) open() else mutableState.update { it.copy(error = "That thread is no longer here") }
    }
}

/** The task of [botId] that [names] says, in the bot's `work` or among the older threads this phone holds. */
internal fun AppState.heldTask(botId: String, names: (WorkTask) -> Boolean): WorkTask? =
    bots.firstOrNull { it.id == botId && !it.deleted }?.let { withOlder(it).work.firstOrNull(names) }

/** [heldTask], one long past the bot's `work` looked for among the computer's older threads and held from then on; null for one that is gone. */
internal suspend fun AppStore.findTask(botId: String, names: (WorkTask) -> Boolean): WorkTask? {
    val now = state.value
    now.heldTask(botId, names)?.let { return it }
    if (threadKeepDays(now.hello) == null) return null
    val found = findOlderThread(names, { state.value.olderThreadsGeneration }) { before ->
        hostQuery("olderThreads", buildJsonObject { put("botId", botId); before?.let { put("before", it) } })
    } ?: return null
    // None paged yet: stale, so the thread list still asks for its first page.
    mutableState.update { it.copy(olderThreads = (it.olderThreads ?: OlderThreads(stale = true)).found(found)) }
    return found.task
}

/** Returns once [thread]'s task runs, or after [most] milliseconds. */
internal suspend fun StateFlow<AppState>.awaitThread(thread: ThreadReference, most: Long) {
    withTimeoutOrNull(most) { first { it.heldTask(thread.botId, thread::names)?.thread != null } }
}

/** The older thread [names] says, page by page through [query] (the host's `olderThreads`); null once none are left.
 *  Asked from the start again when the list was dropped meanwhile ([generation]): a page from before may hold a thread that went. */
internal suspend fun findOlderThread(names: (WorkTask) -> Boolean, generation: () -> Int, query: suspend (before: Long?) -> JsonElement): OlderThread? {
    val asked = generation()
    var before: Long? = null
    while (true) {
        val page = OlderThreads.decode(query(before).jsonObject)
        if (generation() != asked) return findOlderThread(names, generation, query)
        page.threads.firstOrNull { names(it.task) }?.let { return it }
        val next = page.before
        if (!page.more || next == null || next == before) return null
        before = next
    }
}

/** [page] after the older threads held, unless they were dropped since it was asked under [generation]. */
internal fun AppState.takingOlderThreads(generation: Int, page: OlderThreads): AppState =
    if (droppedOlderThreadsSince(generation)) this
    else copy(olderThreads = (olderThreads ?: OlderThreads(more = true)) + page)

/** Whether the older threads were dropped since a page was asked under [generation]: that page, or its failure, is let go. */
internal fun AppState.droppedOlderThreadsSince(generation: Int): Boolean = olderThreadsGeneration != generation

/**
 * The older threads are read again from the start; a page on its way is let go. The ones listed stay ([OlderThreads.restarted])
 * until the first page replaces them, so the list doesn't shrink and grow back on every reconnect.
 */
internal fun AppState.droppingOlderThreads(): AppState = copy(olderThreads = olderThreads?.restarted(), olderThreadsGeneration = olderThreadsGeneration + 1)

/** Another computer's database (the mirror started over): its older threads and the switch it kept go at once (iOS `resetOlderThreads(forget:)`). */
internal fun AppState.forgettingOlderThreads(): AppState = copy(olderThreads = null, cachedBotThreadStatus = null, olderThreadsGeneration = olderThreadsGeneration + 1)

/** Whether the Threads list asks this computer's first page of older threads: none yet, or only the stale ones (iOS `wantsFirstPage`). */
internal val AppState.wantsFirstOlderThreads: Boolean get() = olderThreads?.stale != false

/** [bot] with its computer's older threads it doesn't hold among its `work`, as the Threads list and a thread's page show them. */
internal fun AppState.withOlder(bot: Bot): Bot =
    olderThreads?.of(bot.id)?.takeIf { it.isNotEmpty() }?.let { bot.copy(work = mergedWork(bot.work, it)) } ?: bot
