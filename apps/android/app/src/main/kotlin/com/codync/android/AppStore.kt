package com.codync.android

import android.app.Application
import com.codync.android.core.*
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*

/**
 * One computer's store (iOS `BotStore`): its encrypted link, its mirror and the one writer of its [AppState].
 * `AccountStore` makes one for each computer of the account and retires them with it. This file holds the
 * store's lifecycle (open, retire), the mirror refresh and the helpers every feature uses; the features
 * themselves are `AppStore` extensions in the `AppStore*.kt` files beside it.
 */
class AppStore internal constructor(
    internal val application: Application,
    internal val local: LocalStore,
    computer: Computer,
    contextId: String,
    generation: Int,
    parent: Job,
    /** Saves this computer's latest copy among the account's computers. */
    private val saveComputer: suspend (Computer) -> Unit,
    /** A chat of this computer is to open, over the one in front or in its place ([openBot]): the account has the Bots tab. */
    internal val opened: (AppStore, String, Boolean) -> Unit,
    /** A usage read finished (the account refreshes the Usage widget). */
    internal val usageRead: suspend (AppStore) -> Unit = {},
    /** A task left its bot's box from here ([dropWork]): the account has the Threads tab, which may show its thread. */
    internal val dropped: (ThreadReference) -> Unit = {},
) {
    internal val interruptedBrowsers = mutableMapOf<String, String>()
    internal val browserGrants = mutableMapOf<String, String>()
    internal val browserTaking = mutableSetOf<String>()
    internal val browserLeaving = mutableSetOf<String>()
    val id: String = computer.id
    private val job = SupervisorJob(parent)
    internal val contextScope = CoroutineScope(job + Dispatchers.Main.immediate)
    /** One change to this computer's saved copy at a time (`changeComputer`). */
    internal val computerChanges = Mutex()
    internal val screenTakeovers = Mutex()
    internal val attachments = AttachmentFiles(application, local.directory)
    internal val downloadLocks = ConcurrentHashMap<String, Mutex>()
    internal val imageCopies = CopyRequests()
    internal val mutableState = MutableStateFlow(AppState(computer, contextId = contextId, generation = generation))
    val state = mutableState.asStateFlow()
    internal val feed = TaskFeed(local.directory, computer.id)
    internal var database: MirrorDatabase? = null
    internal var draftBook: DraftBook? = null
    internal var draftWriter: Job? = null
    internal var savedDrafts: Map<String, ComposerDraft> = emptyMap()
    internal var connectionJob: Job? = null
    internal var graceJob: Job? = null
    internal var channel: EncryptedChannel? = null
    internal var foreground = false
    internal val foregroundState = MutableStateFlow(false)
    internal val setupTerminals = mutableMapOf<String, SetupTerminalSession>()
    internal val appConnections = mutableMapOf<String, AppConnectionSession>()
    /** Completed, it ends the connector sign-in that waits for its browser as its Cancel would ([endConnectorSignIn]). */
    internal var signInDeclined: CompletableDeferred<Unit>? = null
    internal val signInCodeAnswer = SignInCodeAnswer()
    internal var voiceBinding: VoiceBinding? = null
    internal var voiceGeneration: Int? = null
    /** A "Talk to Codync" call waiting for the link (`requestCall`). */
    internal var callWait: Job? = null
    internal val transportRequired: Boolean get() = foreground || state.value.voice != null
    internal val sends = mutableSetOf<String>()
    /** The message sent from here last: its row in the queue scrolls into view ([QueuedMessages]). */
    internal var lastSentNonce: String? = null
    internal val actions = mutableMapOf<String, Job>()
    /** The agents' order waiting to go to the host (`setUsageOrder`). */
    internal val usageOrders = Channel<List<String>>(Channel.CONFLATED)
    /** The bots' order waiting to go to the host, with what a refusal does ([reorder]). */
    internal val rosterOrders = Channel<Pair<List<String>, () -> Unit>>(Channel.CONFLATED)
    /** The bots as the mirror last had them; the state shows them with [pendingSectionMoves] laid over (`withMoves`). */
    internal var mirrorBots: List<Bot> = emptyList()
    /** A page of older threads was asked since launch (`thread_list_moved_on_open`). */
    internal var olderThreadsOpened = false
    /** When the Bots list last said *No bots yet* of this computer ([listedEmpty]); null again once that is counted as said too early. */
    internal var listedEmptyAt: Long? = null
    /** Section moves shown but not answered yet, oldest first. */
    internal val pendingSectionMoves = mutableListOf<SectionMove>()
    /** Queued messages taken back here, by the `rev` they had; the state leaves them out until a newer one (`withRemovals`). */
    internal val pendingRemovals = mutableMapOf<String, Long>()
    internal var pluginsRefreshAgain = false
    /** The host version an undecodable event already made the mirror fetch everything again for. */
    internal var rewoundFor: String? = null
    /** The chat a thread is open over ([holdChat]): it loads deeply like the open one; the rest keep a short preview. */
    @Volatile internal var heldChat: String? = null
    /** The chats on screen: a chat is read only while it is. */
    internal val chatViews = ViewCounts()
    /** The thread chats composed, and which of them are on screen: a thread is read only while on screen. */
    internal val threadViews = ThreadViews()
    /** Threads seen here that the mirror may still show a white or red dot for: the state leaves the dot out until the
     *  thread's bot changes again (`withSeenThreads`). */
    internal val seenThreads: MutableSet<String> = ConcurrentHashMap.newKeySet()
    /** Rows each resident chat loads, grown while its reader pages back through history already on the phone. */
    internal val windows = ConcurrentHashMap<String, Int>()
    /** The oldest row each chat's last snapshot held, counted before queued removals hide any. */
    internal val floors = ConcurrentHashMap<String, Long>()
    /** Residency applied by the last snapshot, so a history page can skip a repeat read when this chat's window is already loaded. */
    @Volatile internal var published: Residency? = null
    /** One mirror read applied at a time, so an older snapshot cannot cover a newer resident set. */
    private val refreshes = Mutex()

    /** How much of each chat the next snapshot loads. Never every row: the phone's heap is fixed. */
    internal fun residency(): Residency = Residency(setOfNotNull(state.value.selectedBot, heldChat), windows = windows.toMap())

    /** Opens the mirror and the drafts this phone keeps for the computer; nothing connects yet. */
    internal suspend fun open() {
        val book = DraftBook(local.directory, id)
        withContext(Dispatchers.IO) {
            database = MirrorDatabase(application, local.directory, id)
            database?.recoverInterrupted()
            val mirror = requireNotNull(database)
            // Only pending sends and the drafts' message ids matter here; refresh() right after loads the rows to show.
            val pending = mirror.snapshot(Residency(emptySet(), preview = 0)).pending
            val recovered = book.recover(pending.mapTo(mutableSetOf()) { it.nonce } + mirror.confirmedNonces(book.read()))
            val (restored, lost) = book.withoutMissingFiles(recovered)
            if (lost > 0) Analytics.capture(AnalyticsEvent.DraftFilesRestoreFailed(lost))
            savedDrafts = restored.associateBy { it.botId }
            val threads = mirror.threadList()
            mutableState.update {
                it.copy(drafts = restored.associateBy { draft -> draft.botId }, cachedBotThreadStatus = threads.botThreadStatus, olderThreads = threads.olderThreads,
                    keptNetworks = mirror.networks())
            }
        }
        draftBook = book
        keepThreadList()
        keepNetworks()
        contextScope.launch { watchCloudUpdate(state.map { it.cloudUpdateWaitRuns }) { stalled ->
            if (stalled) Analytics.capture(AnalyticsEvent.CloudUpdateStalled)
            mutableState.update { it.copy(cloudUpdateStalled = stalled) }
        } }
        refresh()
        mutableState.update { it.copy(loading = false) }
    }

    /** Saves what the Threads list goes by as it changes, so the next launch opens it in this order before the hello comes. */
    @OptIn(FlowPreview::class)
    private fun keepThreadList() {
        val mirror = database ?: return
        contextScope.launch {
            state.map { ThreadListCopy(it.knownBotThreadStatus, it.olderThreads) }
                .distinctUntilChanged().drop(1).debounce(1_000)
                .collect { copy -> withContext(Dispatchers.IO) { mirror.saveThreadList(copy) } }
        }
    }

    /** Saves the networks the computer is in as they change, for a launch it is away in. */
    private fun keepNetworks() {
        val mirror = database ?: return
        contextScope.launch {
            state.mapNotNull { it.network?.networks?.map(NetworkInfo::kept) }.distinctUntilChanged()
                .collect { networks -> withContext(Dispatchers.IO) { mirror.saveNetworks(networks) } }
        }
    }

    /** The files this computer's queued messages and drafts still need, so starting up keeps them. */
    internal fun pendingFiles(): List<OutgoingFile> = state.value.pending.flatMap { it.files } + state.value.drafts.values.flatMap { it.files }

    /** Joins every writer before the account closes this computer's database or forgets it. */
    internal suspend fun retire(unregister: Boolean = true) = withContext(NonCancellable) {
        mutableState.update { it.copy(loading = true) }
        retireVoice()
        val writers = actions.values.toList()
        writers.forEach { it.cancel() }; writers.forEach { it.join() }
        val retiringChannel = channel?.takeIf { it.state.value is LinkState.Ready }
        if (unregister && retiringChannel != null) withTimeoutOrNull(2_000) {
            try {
                retiringChannel.call("unregisterDevice")
                for (watch in withContext(Dispatchers.IO) { feed.all() }) retiringChannel.call("unregisterActivity", body("botId" to watch.botId))
            } catch (_: Exception) { }
        }
        // Editing is disabled during retirement; let its last coalesced write finish.
        draftWriter?.join()
        job.cancelAndJoin()
        setupTerminals.clear()
        appConnections.clear()
        signInDeclined = null
        channel?.close(); channel = null
        connectionJob = null; graceJob = null
        actions.clear(); sends.clear(); downloadLocks.clear()
        // A cancelled section move never heard back: it would lie over the next mirror for good.
        pendingSectionMoves.clear(); mirrorBots = emptyList(); seenThreads.clear()
        pendingRemovals.clear()
        pluginsRefreshAgain = false
        rewoundFor = null
        draftWriter = null; draftBook = null; savedDrafts = emptyMap()
        published = null; windows.clear(); floors.clear()
        withContext(Dispatchers.IO) { feed.clear(); database?.close(); database = null }
    }

    /**
     * Deleting the account or starting over: the computer drops this device (`forgetDevice`; one older than that only stops its alerts).
     * Best effort, three seconds at most: the key is erased right after, so a row left behind can't be used.
     */
    internal suspend fun forgetDevice() {
        val ready = channel?.takeIf { it.state.value is LinkState.Ready } ?: return
        withTimeoutOrNull(3_000) {
            for (method in listOf("forgetDevice", "unregisterDevice")) try { ready.call(method); return@withTimeoutOrNull }
                catch (error: CancellationException) { throw error }
                catch (_: Exception) { }
        }
    }

    /** What the account knows about this computer: Codync Cloud runs it, and the cloud's floor for this app version. */
    internal fun setAccountView(cloudHosting: CloudPlacement?, appFloor: String?) {
        mutableState.update { if (it.cloudHosting == cloudHosting && it.appFloor == appFloor) it else it.copy(cloudHosting = cloudHosting, appFloor = appFloor) }
    }

    /** A new name for this computer: its host's `name` event, or a cloud computer renamed from here (shown before its host,
     * asleep perhaps, says so). */
    internal fun setHostName(name: String) = mutableState.update { state ->
        state.hello?.let { state.copy(hello = JsonObject(it + ("name" to JsonPrimitive(name)))) } ?: state
    }

    /** Saves the computer's latest copy (`changeComputer`), then shows it. */
    internal suspend fun save(computer: Computer) {
        saveComputer(computer)
        mutableState.update { it.copy(computer = computer) }
    }

    internal suspend fun refresh() {
        if (database == null) return
        refreshes.withLock { publishSnapshot() }
    }

    private suspend fun publishSnapshot() {
        val mirror = database ?: return
        val wanted = residency()
        val snapshot = try {
            withContext(Dispatchers.IO) { mirror.snapshot(wanted) }
        } catch (_: OutOfMemoryError) {
            // The chats on screen stay as they were; the rows paged back go, so the next load fits.
            Analytics.capture(AnalyticsEvent.ChatOutOfMemory(wanted.full.size, windows.isNotEmpty()))
            windows.clear()
            return
        }
        // Updated in place, never emptied, so a page loading meanwhile doesn't read a chat as having no oldest row.
        val oldest = snapshot.entries.groupBy { it.botId }.mapValues { (_, rows) -> rows.minOf { it.seq } }
        floors.keys.retainAll(oldest.keys)
        floors.putAll(oldest)
        published = wanted
        // Rows the window no longer reaches are paged back again, even after the host had nothing older: from the phone, or
        // from the host those of another computer's group, which the phone doesn't keep.
        val open = state.value.selectedBot
        val stranded = open != null && state.value.historyEnd[open] == HistoryEnd.Complete && floors[open]?.let { withContext(Dispatchers.IO) { mirror.hasOlder(open, it) || !mirror.historyComplete(open) } } == true
        val retainedDraftFiles = state.value.drafts.values.flatMap { it.files }.map { it.path }.toSet()
        val retired = state.value.pending.filter { old -> snapshot.pending.none { it.nonce == old.nonce } }.flatMap { it.files }.filter { it.path !in retainedDraftFiles }
        withContext(Dispatchers.IO) { retired.forEach(attachments::discard) }
        // Like iOS, a screen state this app can't read is a host without remote screen.
        val screen = snapshot.screen?.let { runCatching { ScreenState.decode(it) }.getOrNull() }
        mirrorBots = snapshot.bots
        mutableState.update { current -> current.copy(bots = withSeenThreads(withMoves(snapshot.bots, pendingSectionMoves), seenThreads), entries = withRemovals(snapshot.entries, pendingRemovals),
            // An ended thread that leaves its bot's work stays among the older threads listed.
            olderThreads = current.olderThreads?.let { older ->
                snapshot.bots.fold(older) { o, bot -> o.keep(bot.id, current.bots.firstOrNull { it.id == bot.id }?.work.orEmpty(), bot.work) }
            },
            pending = snapshot.pending, usage = snapshot.usage, screen = screen, mirrorRevision = snapshot.rev, icons = snapshot.icons,
            historyEnd = if (stranded) current.historyEnd - open else current.historyEnd) }
        if (listedEmptyEarly(listedEmptyAt, state.value.bots)) {
            listedEmptyAt = null
            Analytics.capture(AnalyticsEvent.BotListEmptyEarly)
        }
        if (voiceBinding != null && snapshot.bots.none { it.id == voiceBinding?.botId && !it.deleted }) endVoice("Voice chat ended because its bot was removed.")
        if (PushPreferences.tasks(application)) {
            val watched = withContext(Dispatchers.IO) { feed.all().filter { !it.finished }.map { it.botId }.toSet() }
            for (bot in snapshot.bots.filter { it.id in watched }) {
                val watch = withContext(Dispatchers.IO) { feed.local(bot, outsideLine(bot) { it }) }
                if (watch != null) NotificationDisplay.task(application, local.referenceId, id, watch)
            }
        }
    }

    /** The ready channel, waiting briefly for a reconnect or a cloud computer the relay is waking; a timeout is an error
     * the action shows. */
    internal suspend fun ready(): EncryptedChannel = withTimeoutOrNull(20_000) {
        while (true) {
            val active = channel
            // The live link, not the shown one the drop grace holds back.
            val link = active?.state?.value
            if (link is LinkState.Ready) return@withTimeoutOrNull active
            cantWait(link)?.let { throw it }
            delay(100)
        }
        @Suppress("UNREACHABLE_CODE") error("Unreachable") // The loop only leaves by return; the compiler still wants the block to end in a value.
    } ?: throw waitedTooLong(channel?.state?.value)

    /** Runs [operation] as [key], its error shown ([quiet]: only logged, and one that shows stays); not while loading or while [key] still runs.
     *  Whether it started. */
    internal fun action(key: String, quiet: Boolean = false, operation: suspend () -> Unit): Boolean {
        if (state.value.loading || key in state.value.busy) return false
        mutableState.update { it.copy(busy = it.busy + key, error = it.error.takeIf { quiet }) }
        val job = contextScope.launch(start = CoroutineStart.LAZY) {
            try { operation() }
            catch (error: CancellationException) { throw error }
            catch (error: Exception) { if (quiet) android.util.Log.i("Codync", "$key failed: ${error.message}") else showError(error) }
            finally { actions.remove(key); mutableState.update { it.copy(busy = it.busy - key) } }
        }
        actions[key] = job
        job.start()
        return true
    }

    internal fun showError(error: Exception) { mutableState.update { it.copy(error = error.message ?: "Couldn't complete the action.") } }

    /** The app is closing: drop the link and save the drafts on the way out. */
    internal fun close(scope: CoroutineScope) {
        state.value.voice?.id?.let { VoiceService.stop(application, it) }
        voiceBinding?.engine?.end()
        channel?.close()
        val old = database
        val book = draftBook
        val drafts = state.value.drafts.values.toList()
        scope.launch {
            job.cancelAndJoin()
            try { book?.save(drafts) }
            catch (_: Exception) { /* An already closing activity cannot report a storage error. */ }
            finally { old?.close() }
        }
    }
}

fun body(vararg values: Pair<String, String?>): JsonObject = buildJsonObject {
    for ((key, value) in values) if (value != null) put(key, value)
}
